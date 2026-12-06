// Studio | NES mockups: the window's chrome, drawn from Cartwave's tokens.
// Each screen sets window.SCREEN before loading this file; the screen's own
// markup (a dialog, a banner, callouts) is in its <template id="over">.
(function () {
  const S = window.SCREEN || {};
  const svg = (w, body, stroke) => `<svg width="${w}" height="${w}" viewBox="0 0 18 18" fill="none" stroke="${stroke || '#D6D6D6'}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
  const keys = [
    svg(18, '<path d="M2 4h9M2 9h14M2 14h7"/>', '#C7D74E'),
    svg(18, '<path d="M4 2v14M9 2v14M14 2v14"/><path d="M2.5 11h3M7.5 6h3M12.5 9h3"/>', '#8C8C8C'),
  ];
  const transport = [
    '<svg width="14" height="14" viewBox="0 0 16 16"><path d="M4 2l10 6-10 6z" fill="#D6D6D6"/></svg>',
    '<svg width="12" height="12" viewBox="0 0 12 12"><rect width="12" height="12" rx="1.5" fill="#D6D6D6"/></svg>',
    '<svg width="16" height="16" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6" fill="none" stroke="#B9534C" stroke-width="1.8"/></svg>',
    svg(18, '<path d="M5 6h8a3 3 0 0 1 0 6H6"/><path d="M8 9.5L5.5 12 8 14.5"/>'),
  ];
  const cell = (v, l, w, mono) => `<div class="cell" style="width:${w}px"><div class="v" ${mono ? 'style="font-family:MonoApp;font-size:18px"' : ''}>${v}</div><div class="l">${l}</div></div>`;
  const exportKey = `<div class="key" id="exportKey" title="Export">${svg(18, '<path d="M9 2v9"/><path d="M5.5 5.5L9 2l3.5 3.5"/><path d="M3 11v4h12v-4"/>', '#D6D6D6')}</div>`;
  const top = `<div class="top">
    <div class="grp">${keys.map(k => `<div class="key">${k}</div>`).join('')}</div><div class="div28"></div>
    <div class="grp">${transport.map(k => `<div class="key">${k}</div>`).join('')}</div>
    <div style="flex:1"></div>
    <div class="well display">
      <div class="cell" style="width:72px;font-size:11px;font-weight:700;color:#4A4A4A;align-items:flex-start;padding-left:8px">48k<br>24-bit</div><div class="cdiv"></div>
      ${cell('0:00.00', 'TIME', 96)}<div class="cdiv"></div>${cell('1.1.1', 'POSITION', 80, 1)}<div class="cdiv"></div>
      ${cell('–', 'START', 64)}<div class="cdiv"></div>${cell('–', 'LENGTH', 64)}<div class="cdiv"></div>${cell(S.bpm || '150.00', 'BPM', 64)}
    </div>
    <div class="key tap">TAP</div>
    <div style="flex:1"></div>
    <div class="cpu"><span class="l">CPU</span><span class="v">${S.cpu || '4 %'}</span><span class="l">MEM</span><span class="v">100 MB</span></div>
    ${exportKey}
  </div>`;
  let bars = '';
  for (let i = 0; i < 160; i++) { const h = Math.max(2, Math.round(28 * Math.pow(Math.abs(Math.sin(i * 0.37) * Math.cos(i * 0.11)), 0.6) * (1 - i / 220))); bars += `<i style="height:${h - (h % 2)}px"></i>`; }
  const con = S.console || 'NES';
  const top2 = `<div class="top2"><div class="spec">${bars}</div>
    <div class="switch" id="switch"><b class="${S.mode === 'console' ? '' : 'on'}">STUDIO</b><b class="${S.mode === 'console' ? 'on' : ''}">${con}</b></div></div>`;
  const browser = `<div class="browser"><h4>BROWSER</h4><div class="search">Search sounds and clips</div>
    <div class="sec">COLLECTIONS</div><div class="it">Favourites</div><div class="sec">LIBRARY</div>${['Sounds', 'Drums', 'Instruments', 'NES sounds', 'Clips', 'Samples'].map((x, i) => `<div class="it ${i === 0 ? 'sel' : ''}">${x}</div>`).join('')}
    <div class="sec">SOUNDS</div>${['Leads', 'Basses', 'Arpeggios', 'Pads', 'Bells & Keys', 'Game Sounds'].map(x => `<div class="it">› ${x}</div>`).join('')}
    <div class="sec">PLACES</div><div class="it">My sounds</div><div class="it">This project</div></div>`;
  const tracks = S.tracks || [];
  const off = S.banner ? 'style="top:164px"' : '';
  const thead = `<div class="thead" ${off}><span>PARTS</span><span>${S.budget || ''}</span></div>`;
  const W = 760, bars8 = 8;
  let ruler = `<div class="ruler" ${off}>`;
  for (let b = 0; b < bars8; b++) ruler += `<em style="left:${b * W / bars8}px"></em><span style="left:${b * W / bars8 + 4}px">${b + 1}</span>`;
  ruler += '</div>';
  const header = (t, i) => {
    const warn = t.warn ? `<svg width="10" height="9" viewBox="0 0 10 9"><path d="M5 0.5L9.5 8.5H0.5z" fill="#F0A23A"/></svg>` : '';
    return `<div class="hdr"><div class="strip" style="background:linear-gradient(90deg, ${t.c}88, ${t.c})"></div>
      <div class="num">${i + 1}</div><div class="name">${t.name}</div>
      <div class="bline"><div class="badge ${t.warn ? 'warn' : ''}">${warn}${t.ch}</div><div class="preset">${t.sound}</div></div>
      ${t.extra || ''}
      <div class="ms" style="left:256px"><div class="key">M</div><div class="key">S</div></div>
      <div class="pan" style="left:256px"></div>
      <div class="fader" style="left:334px"></div><div class="db" style="left:320px">0.0 dB</div></div>`;
  };
  const lane = (t) => {
    let h = '';
    for (let b = 0; b < bars8; b++) h += `<div class="bar" style="left:${b * W / bars8}px"></div>`;
    (t.clips || []).forEach(c => {
      const x = c[0] * W / bars8, w = c[1] * W / bars8;
      h += `<div class="clip" style="left:${x}px;width:${w - 2}px;background:${t.c}26;border:1px solid ${t.c}"><div class="ch" style="background:${t.c}">${c[2]}</div><div class="cb">`;
      (t.notes || []).forEach(n => { if (n[0] >= c[0] && n[0] < c[0] + c[1]) h += `<div class="n" style="left:${(n[0] - c[0]) * W / bars8}px;top:${n[1]}px;width:${n[2] * W / bars8}px;background:${n[3] || t.c};opacity:${n[4] ?? 1}"></div>`; });
      h += '</div></div>';
    });
    if (t.tag) h += t.tag[3] ? `<div class="tag" style="left:${t.tag[0] * W / bars8}px;top:${t.tag[2] ?? 44}px;background:#1C1C1C;border-color:#5A5A5A;color:#C8C8C8">${t.tag[1]}</div>`
      : `<div class="tag" style="left:${t.tag[0] * W / bars8}px;top:${t.tag[2] ?? 44}px">⚠ ${t.tag[1]}</div>`;
    return `<div class="lane">${h}</div>`;
  };
  const rows = `<div class="rows" style="top:${S.banner ? 192 : 152}px">${tracks.map((t, i) => `<div class="row">${header(t, i)}${lane(t)}</div>`).join('')}</div>`;
  const main = `<div class="main"><div class="hdr" style="background:#0A0A0A"><div class="strip" style="background:linear-gradient(90deg,#000,#1C1C1C 50%,#363636)"></div>
    <div class="name" style="top:28px">Main</div><div class="lbl" style="position:absolute;left:256px;top:20px">PEAK</div><div style="position:absolute;left:256px;top:36px;font-size:12px;font-weight:600">−inf</div>
    <div class="fader" style="left:334px"></div><div class="db" style="left:320px">0.0 dB</div></div><div style="flex:1"></div></div>`;
  const status = `<div class="status"><span>${S.statusL || 'Saved · My song'}</span><span class="r">${S.statusR || ''}</span></div>`;
  const over = document.getElementById('over');
  document.body.insertAdjacentHTML('afterbegin', top + top2 + browser + thead + ruler + rows + main + status + (over ? over.innerHTML : ''));
})();
// ?audit: list app elements whose size is off the 4 px grid (positions follow centring, as in the app) (annotations,
// hairlines, text runs and the drawn spectrum/notes are not layout boxes).
if (location.search.includes('audit')) {
  const bad = [];
  document.querySelectorAll('body *').forEach(e => {
    if (e.closest('.callout,.spec,.cb,svg') || ['SPAN', 'I', 'SVG', 'PATH', 'B', 'BR', 'SCRIPT', 'TEMPLATE'].includes(e.tagName.toUpperCase())) return;
    const r = e.getBoundingClientRect();
    if (r.width <= 1 || r.height <= 1) return;
    const off = [r.width, r.height].map(v => Math.round(v * 10) / 10).filter(v => v % 4 !== 0 && (v - 1) % 4 !== 0 && (v + 1) % 4 !== 0);
    if (off.length && e.children.length === 0 && e.textContent.trim()) return; // text leaves size to their text
    if (off.length) bad.push(`${e.className || e.tagName} ${Math.round(r.left)},${Math.round(r.top)} ${Math.round(r.width)}x${Math.round(r.height)}`);
  });
  const p = document.createElement('pre'); p.id = 'audit'; p.textContent = bad.length + '\n' + bad.join('\n'); document.body.appendChild(p);
}
