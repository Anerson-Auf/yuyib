function changeRows(data) {
  const d = data.delta;
  const result = [];
  const at = cell => cell.x + ', ' + cell.y;
  const showTile = value => value === null ? 'Вне карты' : ['Пусто', 'Пол', 'Стена'][value];
  const markText = m => {
    if (!m) return 'Нет точки';
    return [m.name + '  (' + at(m.cell) + ')', 'Класс ' + m.class,
      ...Object.entries(m.fields).map(([field, value]) => field + ' = ' + value)].join('\n');
  };
  function add(group, tone, action, subject, before, after, cells = [], context = '') {
    const text = [action, subject, before, after, context, ...cells.map(at)].join(' ').toLowerCase();
    result.push({ key: result.length, group, tone, cells, action, subject, before, after, text, context });
  }
  const sizes = d.dimensions.map(value => value.join(' × '));
  if (sizes[0] !== sizes[1]) add('map', 'edit', 'Размер', 'Карта', ...sizes);
  if (d.atlas[0] !== d.atlas[1]) add('map', 'edit', 'Имя PNG', 'Набор', ...d.atlas);
  if (d.image_changed) add('map', 'edit', 'Пиксели', 'Набор', d.atlas[0], d.atlas[1],
    [], 'Других пикселей ' + data.changed_pixels + ' из 2048');
  if (d.order_changed) {
    const orders = data.maps.map(map => map.points.map(pair => '#' + pair[0]).join(', '));
    add('map', 'edit', 'Порядок', 'Точки', ...orders);
  }
  for (const item of d.markers) {
    const { before: a, after: b } = item;
    const id = '#' + item.id;
    if (!a || !b) {
      add('point', b ? 'add' : 'del', b ? 'Создана' : 'Удалена', id, markText(a), markText(b), [(b || a).cell]);
      continue;
    }
    const cells = [a.cell, b.cell];
    const label = a.name === b.name ? a.name : a.name + ' → ' + b.name;
    const change = (action, left, right) => add('point', 'edit', action, id, left, right, cells, label);
    if (at(a.cell) !== at(b.cell)) change('Перенос', at(a.cell), at(b.cell));
    if (a.name !== b.name) change('Имя', a.name, b.name);
    if (a.class !== b.class) change('Класс', a.class, b.class);
    const fields = new Set([...Object.keys(a.fields), ...Object.keys(b.fields)]);
    for (const key of fields) {
      const left = Object.hasOwn(a.fields, key) ? a.fields[key] : undefined;
      const right = Object.hasOwn(b.fields, key) ? b.fields[key] : undefined;
      if (left !== right) {
        const action = left === undefined ? 'Новое поле' : right === undefined ? 'Поле убрано' : 'Значение';
        const show = value => value === undefined ? 'Нет поля' : JSON.stringify(value);
        add('point', 'edit', action, id + ' / ' + key, show(left), show(right), cells, label);
      }
    }
  }
  for (const item of d.tiles) {
    const tone = !item.before && item.after ? 'add' : item.before && !item.after ? 'del' : 'edit';
    const name = item.layer === 'floor' ? 'Пол' : 'Стены';
    add('tile', tone, name, at(item.cell), showTile(item.before), showTile(item.after), [item.cell]);
  }
  return result;
}
