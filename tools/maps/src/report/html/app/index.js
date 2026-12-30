const get = id => document.getElementById(id);
const input = JSON.parse(get('data').textContent);
const changes = changeRows(input);
const groups = get('groups');
const query = get('query');
const sort = get('sort');
const details = get('detail');
let filter = 'all';
let rows = [];
let focusedKey = -1;

input.maps.forEach((map, i) => {
  get('file' + i).textContent = map.filename + '  (' + input.delta.dimensions[i].join(' × ') + ')';
});
for (const button of groups.children) {
  const count = changes.filter(row => button.dataset.filter === 'all' || button.dataset.filter === row.group).length;
  button.textContent += '  ' + count;
  button.setAttribute('aria-pressed', String(button.dataset.filter === filter));
}

function make(tag, text) {
  const element = document.createElement(tag);
  element.textContent = text;
  return element;
}

function renderRow(row) {
  const el = document.createElement('div');
  el.className = 'row grid ' + row.tone;
  for (const value of [row.action, row.subject, row.before, row.after]) {
    const cell = make('span', value);
    cell.title = value;
    el.append(cell);
  }
  return el;
}

function follow(x, y) {
  const accepts = row => row.cells.some(c => c.x === x && c.y === y);
  let ids = rows.reduce((hits, row, n) => {
    if (accepts(row)) hits.push(n);
    return hits;
  }, []);
  if (!ids.length && changes.some(accepts)) {
    filter = 'all';
    query.value = '';
    update();
    ids = [rows.findIndex(accepts)];
  }
  if (ids.length) {
    const cursor = ids.findIndex(id => rows[id].key === focusedKey);
    list.select(ids[(cursor + 1) % ids.length]);
    get('viewport').focus({ preventScroll: true });
  }
}

const highlight = reviewPlan(input, get, follow);
const list = virtualList(get('viewport'), get('space'), 44, renderRow, row => {
  focusedKey = row?.key ?? -1;
  highlight(row);
  details.replaceChildren();
  if (!row) return;
  const heading = [row.action, row.subject, row.context].filter(Boolean).join(' / ');
  details.append(make('h3', heading));
  for (const [label, value] of [['До', row.before], ['После', row.after]]) {
    const line = document.createElement('p');
    line.append(make('b', label), make('span', value));
    details.append(line);
  }
  details.scrollTop = 0;
});

function update() {
  const search = query.value.toLowerCase().trim().replace(/(\d),\s*(\d)/g, '$1, $2');
  rows = changes.filter(row => (filter === 'all' || row.group === filter) && row.text.includes(search));
  if (sort.value === 'action') {
    const collator = new Intl.Collator('ru');
    rows.sort((a, b) => collator.compare(a.action, b.action) || a.key - b.key);
  } else if (sort.value === 'position') {
    const position = row => row.cells[0] ? row.cells[0].y * 128 + row.cells[0].x : Infinity;
    rows.sort((a, b) => position(a) - position(b) || a.key - b.key);
  }
  for (const b of groups.children) b.setAttribute('aria-pressed', String(b.dataset.filter === filter));
  get('empty').hidden = rows.length > 0;
  get('empty').textContent = changes.length ? 'Совпадений нет. Измените запрос или выберите другую группу.' :
    'Нет изменений в размерах, слоях, точках и наборе плиток.';
  get('count').textContent = rows.length + ' из ' + changes.length;
  list.reset(rows);
}

groups.addEventListener('click', event => {
  const btn = event.target.closest('button');
  if (btn) {
    filter = btn.dataset.filter;
    update();
  }
});
query.addEventListener('input', update);
query.addEventListener('keydown', event => {
  if (['Enter', 'ArrowDown'].includes(event.key) && rows.length) {
    event.preventDefault();
    get('viewport').focus();
    list.select(0);
  }
});
sort.addEventListener('change', update);
update();
