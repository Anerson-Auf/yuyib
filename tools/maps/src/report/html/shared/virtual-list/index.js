function virtualList(view, space, height, renderItem, selected) {
  let rows = [];
  let active = -1;
  let scheduled = false;
  const mounted = new Map();

  function paint() {
    scheduled = false;
    const start = Math.max(0, Math.floor(view.scrollTop / height) - 3);
    const end = Math.min(rows.length, Math.ceil((view.scrollTop + view.clientHeight) / height) + 3);
    const keep = new Set(rows.slice(start, end).map(item => item.key));
    for (const [id, node] of mounted) {
      if (!keep.has(id)) {
        node.remove();
        mounted.delete(id);
      }
    }
    let previous = null;
    for (let i = start; i < end; i++) {
      const row = rows[i];
      let node = mounted.get(row.key);
      if (!node) {
        node = renderItem(row);
        node.id = 'change-' + row.key;
        node.setAttribute('role', 'option');
        node.style.height = height + 'px';
        mounted.set(row.key, node);
      }
      node.style.top = (i * height) + 'px';
      node.dataset.index = String(i);
      node.setAttribute('aria-setsize', String(rows.length));
      node.setAttribute('aria-posinset', String(i + 1));
      node.setAttribute('aria-selected', String(i === active));
      const next = previous ? previous.nextSibling : space.firstChild;
      if (node !== next) space.insertBefore(node, next);
      previous = node;
    }
    const current = mounted.get(rows[active]?.key);
    if (current) view.setAttribute('aria-activedescendant', current.id);
    else view.removeAttribute('aria-activedescendant');
  }

  function requestPaint() {
    if (!scheduled) requestAnimationFrame(paint);
    scheduled = true;
  }

  function select(index, scroll = true) {
    active = rows.length ? Math.max(0, Math.min(index, rows.length - 1)) : -1;
    if (scroll && active >= 0) {
      const y = active * height;
      if (y < view.scrollTop) view.scrollTop = y;
      if (y + height > view.scrollTop + view.clientHeight) view.scrollTop = y + height - view.clientHeight;
    }
    paint();
    selected(rows[active]);
  }

  view.addEventListener('keydown', event => {
    const page = Math.max(1, Math.floor(view.clientHeight / height));
    const moves = { ArrowDown: active + 1, ArrowUp: active - 1, PageDown: active + page,
      PageUp: active - page, Home: 0, End: rows.length - 1 };
    if (Object.hasOwn(moves, event.key)) {
      event.preventDefault();
      select(moves[event.key]);
    }
  });
  view.addEventListener('click', event => {
    const target = event.target.closest('[role=option]');
    if (target) {
      view.focus({ preventScroll: true });
      select(Number(target.dataset.index));
    }
  });
  view.addEventListener('scroll', requestPaint, { passive: true });
  new ResizeObserver(requestPaint).observe(view);
  return {
    reset(nextRows) {
      const previous = rows[active]?.key;
      rows = nextRows;
      view.hidden = !rows.length;
      space.style.height = (height * rows.length) + 'px';
      const index = rows.findIndex(row => row.key === previous);
      if (index < 0) view.scrollTop = 0;
      select(index < 0 ? 0 : index);
    },
    select,
  };
}
