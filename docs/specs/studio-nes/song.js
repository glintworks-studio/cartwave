// The example song used on every screen: five parts named by role, one per NES channel.
window.SONG = function (mode) {
  const mel = [[0, 24, .4], [.5, 16, .3], [1, 20, .5], [1.75, 12, .3], [2, 8, .25], [2, 22, .25, null, mode === 'console' ? .3 : 1], [2, 34, .25, null, mode === 'console' ? .3 : 1], [2.5, 18, .4], [3, 26, .3], [3.5, 14, .5], [4, 20, .4], [4.5, 10, .3], [5, 24, .5]];
  const har = []; [30, 26, 32, 28, 30, 26, 32, 28].forEach((y, b) => { har.push([b, y, .9]); har.push([b, y + 8, .9, null, mode === 'console' ? .3 : 1]); har.push([b, y + 16, .9, null, mode === 'console' ? .3 : 1]); });
  for (const n of har) if (n[1] > 46) n[1] = 46;
  const bass = [[0, 40, .4], [.5, 34, .4], [1, 44, .4], [1.5, 36, .4], [2, 40, .4], [2.5, 34, .4], [3, 44, .4], [3.5, 36, .4], [4, 40, .4], [4.5, 34, .4], [5, 44, .4], [5.5, 36, .4], [6, 40, .4], [6.5, 34, .4], [7, 44, .4], [7.5, 36, .4]];
  const dr = []; for (let i = 0; i < 32; i++) dr.push([i / 4 + 2, i % 2 ? 14 : 40, .06]);
  const smp = [[2, 36, .12], [3, 36, .12], [4, 36, .12], [5, 36, .12], [6, 36, .12], [7, 36, .12]];
  return [
    { name: 'Melody', ch: 'Pulse 1', sound: 'Bright Square Lead', c: '#4FA8E0', clips: [[0, 6, 'Hook']], notes: mel },
    { name: 'Harmony', ch: 'Pulse 2', sound: 'Soft Square Pad', c: '#5DC8C0', clips: [[0, 8, 'Chords']], notes: har },
    { name: 'Bass', ch: 'Triangle', sound: 'Round Triangle Bass', c: '#7F86E0', clips: [[0, 8, 'Bassline']], notes: bass },
    { name: 'Drums', ch: 'Noise', sound: 'Punchy Noise Kit', c: '#B5AC98', clips: [[2, 6, 'Beat']], notes: dr },
    { name: 'Samples', ch: 'Samples', sound: 'Kick and Snare', c: '#E39A42', clips: [[2, 6, 'Hits']], notes: smp },
  ];
};
