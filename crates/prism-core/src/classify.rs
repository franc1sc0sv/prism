//! Turns raw processes into categories and groups using generic signals only.
//!
//! Order of signals (first match wins):
//! 1. rule packs (built-in + user + learned), matched on exe / name / args
//! 2. app bundle: the outermost `.app` in the executable path, or the app that is
//!    "responsible" for an XPC helper (the same attribution Activity Monitor uses)
//! 3. path heuristics: system paths, project folders, interpreters, other daemons

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::sampler::{ProcInfo, Sampler};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord, Default)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Agent,
    Vm,
    App,
    Service,
    Devtool,
    Background,
    System,
    #[default]
    Unclassified,
}

impl Category {
    pub fn title(self) -> &'static str {
        match self {
            Category::Agent => "AI agents",
            Category::Vm => "Virtual machines",
            Category::App => "Apps",
            Category::Service => "Services",
            Category::Devtool => "Dev tools",
            Category::Background => "Background agents",
            Category::System => "macOS",
            Category::Unclassified => "Unclassified",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub category: Category,
    pub label: String,
    #[serde(default)]
    pub exe: Vec<String>,
    #[serde(default)]
    pub name: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RulePack {
    #[serde(default)]
    pub rule: Vec<Rule>,
}

pub const DEFAULT_RULES: &str = include_str!("../../../rules/default.toml");

impl RulePack {
    pub fn builtin() -> Self {
        toml::from_str(DEFAULT_RULES).expect("built-in rule pack is valid")
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(text)?)
    }

    /// User and learned rules go first so they override the built-in pack.
    pub fn prepend(&mut self, other: RulePack) {
        let mut rules = other.rule;
        rules.append(&mut self.rule);
        self.rule = rules;
    }
}

/// A classified process.
#[derive(Debug, Clone, Serialize)]
pub struct Proc {
    #[serde(flatten)]
    pub info: ProcInfo,
    pub category: Category,
    /// Group label inside its category ("Chrome", "Test runners", "Postgres"…).
    pub label: String,
    /// The app this process belongs to or was launched from (nearest app bundle).
    pub app: Option<String>,
    /// Pid of the AI agent session this process descends from, if any.
    pub agent: Option<i32>,
    /// Project folder inferred from the path or command line.
    pub project: Option<String>,
    /// True when the parent is gone (re-parented to launchd) but it is not a daemon.
    pub orphan: bool,
}

/// One row in a grouped view.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub category: Category,
    pub label: String,
    pub cores: f64,
    pub mem: u64,
    pub count: usize,
    pub pids: Vec<i32>,
}

pub struct Classifier {
    rules: RulePack,
    home: String,
    cache: HashMap<(i32, u64), (Category, String, Option<String>)>,
}

unsafe extern "C" {
    /// Private but stable libsystem call, used by Activity Monitor to attribute XPC helpers.
    fn responsibility_get_pid_responsible_for_pid(pid: i32) -> i32;
}

fn responsible_pid(pid: i32) -> Option<i32> {
    // SAFETY: plain lookup; returns -1 on failure.
    let r = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
    (r > 0 && r != pid).then_some(r)
}

impl Classifier {
    pub fn new(rules: RulePack) -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        Self { rules, home, cache: HashMap::new() }
    }

    pub fn classify(&mut self, sampler: &mut Sampler, procs: Vec<ProcInfo>) -> Vec<Proc> {
        let by_pid: HashMap<i32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        let live: std::collections::HashSet<(i32, u64)> = procs.iter().map(|p| (p.pid, p.start)).collect();
        self.cache.retain(|k, _| live.contains(k));

        // Pass 1: own nature of each process (cached per process lifetime).
        let mut base: Vec<(Category, String, Option<String>)> = Vec::with_capacity(procs.len());
        for p in &procs {
            let key = (p.pid, p.start);
            if let Some(c) = self.cache.get(&key) {
                base.push(c.clone());
                continue;
            }
            let c = self.own_nature(sampler, p);
            self.cache.insert(key, c.clone());
            base.push(c);
        }

        // Pass 2: relationships (agent session, launching app, VM owner, orphans).
        let mut out = Vec::with_capacity(procs.len());
        for (i, p) in procs.iter().enumerate() {
            let (mut category, mut label, project) = base[i].clone();
            let mut app = app_bundle(&p.path);
            let mut agent = None;
            let mut cur = p.ppid;
            let mut hops = 0;
            while cur > 1 && hops < 64 {
                let Some(&j) = by_pid.get(&cur) else { break };
                if agent.is_none() && base[j].0 == Category::Agent {
                    agent = Some(cur);
                }
                if app.is_none() {
                    app = app_bundle(&procs[j].path);
                }
                cur = procs[j].ppid;
                hops += 1;
            }
            if app.is_none()
                && let Some(r) = responsible_pid(p.pid)
                && let Some(&j) = by_pid.get(&r)
            {
                app = app_bundle(&procs[j].path);
            }
            // A VM is labelled by the app that runs it ("Docker", "UTM"…).
            if category == Category::Vm
                && let Some(a) = &app
            {
                label = a.clone();
            }
            // System XPC helpers working for an app count toward that app.
            if category == Category::System
                && p.path.contains(".xpc/")
                && let Some(a) = &app
                && !a.is_empty()
            {
                category = Category::App;
                label = a.clone();
            }
            let orphan = p.ppid == 1
                && matches!(category, Category::Devtool | Category::Unclassified)
                && p.uid != 0;
            out.push(Proc { info: p.clone(), category, label, app, agent, project, orphan });
        }
        out
    }

    fn own_nature(&self, sampler: &mut Sampler, p: &ProcInfo) -> (Category, String, Option<String>) {
        let path = p.path.to_lowercase();
        let name = p.name.to_lowercase();
        // Cheap signals first: exe and name rules, app bundles and system paths
        // never need the command line, which is the expensive read.
        for r in &self.rules.rule {
            if r.exe.iter().any(|g| glob(g, &path)) || r.name.iter().any(|g| glob(g, &name)) {
                return (r.category, r.label.clone(), self.project_of(&p.path).or_else(|| cwd_project(p.pid, &self.home)));
            }
        }
        if let Some(app) = app_bundle(&p.path) {
            return (Category::App, app, None);
        }
        if is_system_path(&p.path) || p.path.is_empty() {
            return (Category::System, "macOS".into(), None);
        }

        let args = sampler.args(p).map(str::to_lowercase);
        let project = args
            .as_deref()
            .and_then(|a| self.project_of(a))
            .or_else(|| self.project_of(&p.path))
            .or_else(|| cwd_project(p.pid, &self.home));
        if let Some(a) = args.as_deref() {
            for r in &self.rules.rule {
                if r.args.iter().any(|g| glob(g, a)) {
                    return (r.category, r.label.clone(), project);
                }
            }
        }
        if project.is_some() || is_dev_path(&path) {
            return (Category::Devtool, tool_label(p, args.as_deref()), project);
        }
        if path.starts_with("/library/") || path.starts_with("/opt/") || path.starts_with("/usr/local/") {
            let label = std::path::Path::new(&p.path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.name.clone());
            return (Category::Background, label, project);
        }
        (Category::Unclassified, p.name.clone(), project)
    }

    /// A project is a folder under the home directory that holds the executable or
    /// a script argument, cut just above common build or dependency folders.
    fn project_of(&self, text: &str) -> Option<String> {
        if self.home.is_empty() {
            return None;
        }
        let home = self.home.to_lowercase();
        let lower = text.to_lowercase();
        let at = lower.find(&format!("{home}/"))?;
        let rest = &text[at + home.len() + 1..];
        let rest = rest.split(' ').next().unwrap_or(rest);
        const STOP: [&str; 8] = ["/node_modules/", "/target/", "/.venv/", "/venv/", "/vendor/", "/dist/", "/build/", "/.git/"];
        let cut = STOP.iter().filter_map(|s| rest.find(s)).min()?;
        let dir = &rest[..cut];
        if dir.starts_with("Library/") || dir.starts_with('.') {
            return None;
        }
        Some(dir.rsplit('/').next().unwrap_or(dir).to_string())
    }
}

/// Sum processes into rows: per category, then per label.
pub fn group(procs: &[Proc]) -> Vec<Group> {
    let mut map: HashMap<(Category, String), Group> = HashMap::new();
    for p in procs {
        let g = map.entry((p.category, p.label.clone())).or_insert_with(|| Group {
            category: p.category,
            label: p.label.clone(),
            cores: 0.0,
            mem: 0,
            count: 0,
            pids: Vec::new(),
        });
        g.cores += p.info.cores;
        g.mem += p.info.mem;
        g.count += 1;
        g.pids.push(p.info.pid);
    }
    let mut v: Vec<Group> = map.into_values().collect();
    v.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(b.mem.cmp(&a.mem)));
    v
}

/// Outermost `.app` bundle name in a path: helpers nested inside an app's
/// Frameworks folder resolve to the main app.
pub fn bundle_name(path: &str) -> Option<String> {
    let idx = path
        .find(".app/")
        .or_else(|| path.find(".app.bundle/"))
        .or_else(|| path.ends_with(".app").then(|| path.len() - 4))?;
    let before = &path[..idx];
    let name = before.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// The app a process belongs to, or None when its bundle is part of macOS itself
/// (loginwindow, Dock, ControlCenter, WiFiAgent… under `/System/Library` and friends).
/// Those count as macOS, not as apps. Apple apps people open themselves live in
/// `/System/Applications` (Notes, Terminal) or the Safari cryptex, and stay apps.
pub fn app_bundle(path: &str) -> Option<String> {
    let name = bundle_name(path)?;
    let user_facing = path.contains("/System/Applications/") || path.contains("/Cryptexes/App/");
    (user_facing || !is_system_path(path)).then_some(name)
}

fn is_system_path(p: &str) -> bool {
    ["/System/", "/usr/libexec/", "/usr/sbin/", "/usr/bin/", "/sbin/", "/bin/", "/Library/Apple/", "/private/var/db/"]
        .iter()
        .any(|s| p.starts_with(s))
}

fn is_dev_path(p: &str) -> bool {
    ["/node_modules/", "/target/", "/.venv/", "/.cargo/", "/.rustup/", "/.nvm/", "/.bun/", "/go/bin/", "/.pyenv/", "/homebrew/", "/corepack/", "/.local/bin/", "/.local/share/", "/.npm/", "/.deno/"]
        .iter()
        .any(|s| p.contains(s))
        || ["node", "bun", "deno", "python", "python3", "ruby", "java"].iter().any(|n| p.ends_with(&format!("/{n}")))
}

/// Human label for an interpreter-run tool: the script or package name, not "node".
fn tool_label(p: &ProcInfo, args: Option<&str>) -> String {
    // A native tool (not an interpreter) is named by its own executable.
    const INTERPRETERS: [&str; 9] = ["node", "bun", "deno", "python", "python3", "ruby", "java", "perl", "php"];
    let exe = std::path::Path::new(&p.path).file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_interp = INTERPRETERS.iter().any(|i| exe == *i || exe.starts_with(&format!("{i}3.")) || exe.starts_with(&format!("{i}@")));
    if !is_interp {
        return p.name.clone();
    }
    if let Some(a) = args {
        for tok in a.split(' ').skip(1) {
            if tok.starts_with('-') || tok.is_empty() || tok.chars().all(|c| c.is_ascii_digit() || c == '.') {
                continue;
            }
            let mut parts = tok.rsplit('/');
            let file = parts.next().unwrap_or(tok);
            let stem = file.split('.').next().unwrap_or(file);
            if stem.is_empty() {
                continue;
            }
            // "server.js", "index.js", "main.py"… say nothing; their folder does.
            const GENERIC: [&str; 9] = ["index", "cli", "main", "server", "app", "run", "start", "bin", "dist"];
            if GENERIC.contains(&stem) {
                if let Some(dir) = parts.find(|d| !d.is_empty() && !GENERIC.contains(d) && *d != "src" && *d != "build") {
                    return dir.to_string();
                }
            }
            return stem.to_string();
        }
    }
    p.name.clone()
}

/// `*` wildcard match; pattern and text are compared case-insensitively.
pub fn glob(pattern: &str, text: &str) -> bool {
    let pat = pattern.to_lowercase();
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == text;
    }
    let mut pos = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 {
            return text.len() >= pos + part.len() && text[pos..].ends_with(part);
        } else {
            match text[pos..].find(part) {
                Some(f) => pos += f + part.len(),
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_works() {
        assert!(glob("*vitest*", "node (vitest 1)"));
        assert!(glob("postgres", "postgres"));
        assert!(!glob("postgres", "postgres-exporter"));
        assert!(glob("*/bin/claude", "/usr/local/bin/claude"));
        assert!(!glob("*/bin/claude", "/usr/local/bin/claude-x"));
    }

    #[test]
    fn bundles_resolve_to_outer_app() {
        assert_eq!(
            bundle_name("/Applications/Slack.app/Contents/Frameworks/Slack Helper (Renderer).app/Contents/MacOS/x").as_deref(),
            Some("Slack")
        );
        assert_eq!(bundle_name("/usr/bin/top"), None);
    }

    #[test]
    fn bundles_that_are_part_of_macos_are_not_apps() {
        for path in [
            "/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow",
            "/System/Library/CoreServices/ControlCenter.app/Contents/MacOS/ControlCenter",
            "/System/Library/CoreServices/WiFiAgent.app/Contents/MacOS/WiFiAgent",
            "/System/Library/PrivateFrameworks/SiriUI.framework/Siri.app/Contents/MacOS/Siri",
            "/Library/Apple/System/Library/CoreServices/XProtect.app/Contents/MacOS/XProtect",
            "/usr/libexec/Foo.app/Contents/MacOS/Foo",
        ] {
            assert_eq!(app_bundle(path), None, "{path}");
        }
        for (path, name) in [
            ("/System/Applications/Notes.app/Contents/MacOS/Notes", "Notes"),
            ("/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal", "Terminal"),
            ("/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari", "Safari"),
            ("/Applications/Slack.app/Contents/MacOS/Slack", "Slack"),
            ("/Library/Application Support/Vendor/Agent.app/Contents/MacOS/Agent", "Agent"),
        ] {
            assert_eq!(app_bundle(path).as_deref(), Some(name), "{path}");
        }
    }

    #[test]
    fn builtin_rules_parse() {
        assert!(!RulePack::builtin().rule.is_empty());
    }

    #[test]
    fn docker_vms_are_virtual_machines_owned_by_docker() {
        let rules = RulePack::builtin();
        for path in [
            "/System/Library/Frameworks/Virtualization.framework/Versions/A/XPCServices/com.apple.Virtualization.VirtualMachine.xpc/Contents/MacOS/com.apple.Virtualization.VirtualMachine",
            "/Applications/Docker.app/Contents/Helpers/Docker Sailor.app/Contents/MacOS/com.docker.sailor",
        ] {
            let path = path.to_lowercase();
            let rule = rules.rule.iter().find(|r| r.exe.iter().any(|g| glob(g, &path)));
            assert_eq!(rule.map(|r| r.category), Some(Category::Vm), "{path}");
        }
        assert_eq!(
            bundle_name("/Applications/Docker.app/Contents/Helpers/Docker Sailor.app/Contents/MacOS/com.docker.sailor").as_deref(),
            Some("Docker")
        );
    }
}

/// Project = the working directory's folder name, when it is inside the home folder.
fn cwd_project(pid: i32, home: &str) -> Option<String> {
    let cwd = crate::sampler::cwd(pid)?;
    let rest = cwd.strip_prefix(home)?.trim_start_matches('/');
    if rest.is_empty() || rest.starts_with("Library") || rest.starts_with('.') {
        return None;
    }
    cwd.rsplit('/').next().map(str::to_string)
}
