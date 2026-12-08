import glob
css=open('style.css').read()
I={'ov':'<rect x="3" y="3" width="7" height="7" rx="2"/><rect x="14" y="3" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><rect x="14" y="14" width="7" height="7" rx="2"/>',
'pr':'<path d="M9 6h12M9 12h12M9 18h12"/><circle cx="4.5" cy="6" r="1"/><circle cx="4.5" cy="12" r="1"/><circle cx="4.5" cy="18" r="1"/>',
'sv':'<path d="M21 8l-9-5-9 5 9 5 9-5z"/><path d="M3 8v8l9 5 9-5V8"/><path d="M12 13v8"/>',
'cl':'<path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"/><path d="M19 16l.7 1.8 1.8.7-1.8.7L19 21l-.7-1.8-1.8-.7 1.8-.7z"/>',
'dk':'<path d="M21 12A9 9 0 1 1 12 3v9z"/><path d="M15 3.6A9 9 0 0 1 20.4 9H15z"/>'}
def rail(on): return '<div class="rail"><div class="tl"><i></i><i></i><i></i></div>'+''.join(f'<div class="ic{" on" if k==on else ""}"><svg viewBox="0 0 24 24">{I[k]}</svg></div>' for k in I)+'</div>'
def page(ps): return f'<!doctype html><html><head><meta charset="utf-8"><style>{css}</style></head><body>'+''.join(f'<div class="wall"{" style=\"margin-top:18px\"" if i else ""}><div class="win">{rail(on)}<div class="main">{h}</div></div></div>' for i,(on,h) in enumerate(ps))+'</body></html>'
S=[(f.split('-')[1].split('.')[0],open(f).read()) for f in sorted(glob.glob('s*-*.html'))]
open('all.html','w').write(page(S))
for i,s in enumerate(S): open(f'out{i+1}.html','w').write(page([s]))
