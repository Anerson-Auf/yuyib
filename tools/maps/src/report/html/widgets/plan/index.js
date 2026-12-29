function reviewPlan(data, get, follow) {
  const d = data.delta;
  const canvas = get('plan');
  const base = document.createElement('canvas');
  const ctx = base.getContext('2d');
  const view = canvas.getContext('2d');
  const palette = { add: '#50c8a7', del: '#ff887b', edit: '#ffc453' };
  const sheets = [get('old'), get('new')];
  const sizes = d.dimensions;
  const atlas = data.maps.map(map => Uint8ClampedArray.from(map.pixels));
  const mask = new Uint8ClampedArray(atlas[0].length);
  sheets.forEach((sheet, i) => {
    sheet.getContext('2d').putImageData(new ImageData(atlas[i], 64, 32), 0, 0);
    get('atlas' + i).textContent = d.atlas[i];
  });
  for (let i = 0; i < mask.length; i += 4) {
    if (atlas[0].subarray(i, i + 4).some((c, j) => c !== atlas[1][i + j])) {
      mask.set([214, 81, 49, 255], i);
    }
  }
  get('mask').getContext('2d').putImageData(new ImageData(mask, 64, 32), 0, 0);
  get('pixelCount').textContent = d.image_changed ? 'Изменено пикселей ' + data.changed_pixels : 'Пиксели совпадают';
  get('pixelHint').textContent = d.image_changed ? 'Выделены отличия' : 'Нет отличий';

  let mode = 2;
  let active;
  let step = 1;
  let ox = 0;
  let oy = 0;
  const x = cell => ox + step * cell.x;
  const y = cell => oy + step * cell.y;
  function paint() {
    view.clearRect(0, 0, canvas.width, canvas.height);
    view.drawImage(base, 0, 0);
    if (!active) return;
    for (const cell of active.cells) {
      const w = Math.max(step, 12);
      const left = x(cell) + (step - w) / 2;
      const top = y(cell) + (step - w) / 2;
      view.strokeStyle = '#17202b';
      view.lineWidth = 6;
      view.strokeRect(left, top, w, w);
      view.strokeStyle = '#fff';
      view.lineWidth = 3;
      view.strokeRect(left, top, w, w);
    }
  }
  function dot(cell, color, radius) {
    const cx = x(cell) + step / 2, cy = y(cell) + step / 2;
    ctx.beginPath();
    ctx.moveTo(cx - radius, cy);
    ctx.lineTo(cx, cy - radius);
    ctx.lineTo(cx + radius, cy);
    ctx.lineTo(cx, cy + radius);
    ctx.closePath();
    ctx.fillStyle = color;
    ctx.fill();
    ctx.lineWidth = 1.5;
    ctx.strokeStyle = '#131921';
    ctx.stroke();
  }
  function redraw() {
    const box = canvas.getBoundingClientRect();
    const scale = Math.min(2, window.devicePixelRatio || 1);
    base.width = canvas.width = Math.max(1, Math.round(box.width * scale));
    base.height = canvas.height = Math.max(1, Math.round(box.height * scale));
    const i = mode === 0 ? 0 : 1;
    const map = data.maps[i];
    const [w, h] = mode === 2 ? sizes[0].map((n, k) => Math.max(n, sizes[1][k])) : sizes[i];
    step = Math.min((canvas.width - 30 * scale) / w, (canvas.height - 30 * scale) / h);
    if (step <= 0) return;
    ox = Math.round((canvas.width - step * w) / 2);
    oy = Math.round((canvas.height - step * h) / 2);
    ctx.imageSmoothingEnabled = false;
    for (let n = 0; n < map.floor.length; n++) {
      const left = Math.round(ox + (n % sizes[i][0]) * step);
      const top = Math.round(oy + Math.floor(n / sizes[i][0]) * step);
      for (const gid of [map.floor[n], map.walls[n]]) {
        if (gid) ctx.drawImage(sheets[i], 32 * (gid - 1), 0, 32, 32, left, top, Math.ceil(step), Math.ceil(step));
      }
    }
    const radius = Math.max(1.7, Math.min(8 * scale, step * 0.32));
    for (const [, cell] of map.points) dot(cell, mode === 2 ? '#a9b8c2' : palette.edit, radius);
    if (mode === 2) {
      for (const item of d.tiles) {
        const color = !item.before && item.after ? palette.add : item.before && !item.after ? palette.del : palette.edit;
        if ((item.before === null && item.after === 0) || (item.after === null && item.before === 0)) continue;
        ctx.fillStyle = color + 'b0';
        ctx.fillRect(x(item.cell), y(item.cell), step, step);
        if (step > 5) {
          ctx.strokeStyle = color;
          ctx.lineWidth = Math.min(2 * scale, step / 4);
          ctx.strokeRect(x(item.cell), y(item.cell), step, step);
        }
      }
      for (const { before: a, after: b } of d.markers) {
        if (a && b && (a.cell.x !== b.cell.x || a.cell.y !== b.cell.y)) {
          ctx.beginPath();
          ctx.moveTo(x(a.cell) + step / 2, y(a.cell) + step / 2);
          ctx.lineTo(x(b.cell) + step / 2, y(b.cell) + step / 2);
          ctx.lineWidth = 2 * scale;
          ctx.strokeStyle = palette.edit;
          ctx.stroke();
          dot(a.cell, '#fff', radius);
        }
        dot((b || a).cell, a && b ? palette.edit : b ? palette.add : palette.del, radius * 1.2);
      }
    }
    paint();
  }
  get('mode').addEventListener('click', event => {
    const btn = event.target.closest('button');
    if (!btn) return;
    mode = Number(btn.dataset.mode);
    for (const button of get('mode').children) button.setAttribute('aria-pressed', String(btn === button));
    redraw();
  });
  canvas.addEventListener('click', event => {
    const r = canvas.getBoundingClientRect();
    const col = Math.floor(((event.clientX - r.left) * canvas.width / r.width - ox) / step);
    const row = Math.floor(((event.clientY - r.top) * canvas.height / r.height - oy) / step);
    follow(col, row);
  });
  new ResizeObserver(redraw).observe(canvas);
  redraw();
  return row => { active = row; paint(); };
}
