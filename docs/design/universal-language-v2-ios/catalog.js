/* Universal Language v2.1 · local UI demonstration, no network or business operations. */
(() => {
  'use strict';
  const byId = id => document.getElementById(id);
  const root = document.documentElement;
  const theme = byId('theme');
  const density = byId('density');
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  const icon = name => {
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('class', 'ul-icon');
    svg.setAttribute('aria-hidden', 'true');
    const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    use.setAttribute('href', '#i-' + name);
    svg.append(use);
    return svg;
  };
  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  };
  const announce = message => { byId('announcement').textContent = message; };
  const showToast = message => {
    byId('toast-message').textContent = message;
    byId('toast').hidden = false;
  };
  byId('toast-close').addEventListener('click', () => { byId('toast').hidden = true; });
  const swatches = [
    ['canvas', '页面背景'], ['surface', '内容表面'], ['navigation', '导航底色'],
    ['text', '主要文字'], ['action', '主操作'], ['accent', '操作蓝']
  ];
  function updateSwatches() {
    const values = getComputedStyle(root);
    byId('swatches').replaceChildren(...swatches.map(([name, label]) => {
      const box = el('div', 'ul-swatch');
      const color = el('div', 'ul-swatch-color');
      color.style.background = `var(--ul-${name})`;
      box.append(color, el('span', '', label), el('code', '', values.getPropertyValue('--ul-' + name).trim()));
      return box;
    }));
  }
  function readPreference(key, fallback, valid) {
    try { const value = localStorage.getItem('universal-v2-' + key); return valid.includes(value) ? value : fallback; }
    catch { return fallback; }
  }
  function savePreference(key, value) {
    try { localStorage.setItem('universal-v2-' + key, value); } catch { /* storage optional */ }
  }
  theme.value = readPreference('theme', 'system', ['system', 'light', 'dark']);
  density.value = readPreference('density', 'compact', ['comfortable', 'compact']);
  root.dataset.theme = theme.value;
  root.dataset.density = density.value;
  theme.addEventListener('change', () => {
    root.dataset.theme = theme.value;
    savePreference('theme', theme.value);
    updateSwatches();
    announce('预览主题已切换为' + theme.selectedOptions[0].textContent);
  });
  density.addEventListener('change', () => {
    root.dataset.density = density.value;
    savePreference('density', density.value);
    announce('列表已切换为' + density.selectedOptions[0].textContent + '模式');
  });
  media.addEventListener('change', updateSwatches);
  updateSwatches();

  document.querySelectorAll('[data-feedback]').forEach(button => button.addEventListener('click', () => showToast(button.dataset.feedback)));
  document.querySelectorAll('[data-favorite]').forEach(button => button.addEventListener('click', () => {
    const pressed = button.getAttribute('aria-pressed') !== 'true';
    button.setAttribute('aria-pressed', String(pressed));
    announce(pressed ? '示例已收藏' : '示例已取消收藏');
  }));
  byId('sync').addEventListener('click', event => {
    const on = event.currentTarget.getAttribute('aria-checked') !== 'true';
    event.currentTarget.setAttribute('aria-checked', String(on));
    announce('示例开关已' + (on ? '开启' : '关闭') + '，未改变真实同步设置');
  });
  byId('level').addEventListener('input', event => {
    byId('level-output').textContent = event.target.value + '%';
    event.target.setAttribute('aria-valuetext', event.target.value + '%');
  });
  byId('sample-form').addEventListener('submit', event => {
    event.preventDefault();
    const field = byId('sample-name');
    const invalid = !field.value.trim();
    field.setAttribute('aria-invalid', String(invalid));
    byId('name-error').hidden = !invalid;
    byId('form-success').hidden = invalid;
    if (invalid) field.focus();
  });
  byId('sample-name').addEventListener('input', event => {
    if (event.target.value.trim()) { event.target.removeAttribute('aria-invalid'); byId('name-error').hidden = true; }
    byId('form-success').hidden = true;
  });

  const invokers = new WeakMap();
  function openDialog(dialog, invoker) { invokers.set(dialog, invoker); dialog.showModal(); }
  document.querySelectorAll('dialog').forEach(dialog => dialog.addEventListener('close', () => {
    const invoker = invokers.get(dialog);
    if (invoker && invoker.isConnected) invoker.focus();
  }));
  document.querySelectorAll('[data-new]').forEach(button => button.addEventListener('click', () => {
    byId('new-name').removeAttribute('aria-invalid'); byId('new-error').hidden = true;
    openDialog(byId('new-dialog'), button);
  }));
  byId('new-cancel').addEventListener('click', () => byId('new-dialog').close());
  byId('detail-close').addEventListener('click', () => byId('detail-dialog').close());
  byId('delete-demo').addEventListener('click', event => openDialog(byId('delete-dialog'), event.currentTarget));
  byId('delete-cancel').addEventListener('click', () => byId('delete-dialog').close());
  byId('delete-confirm').addEventListener('click', () => { byId('delete-dialog').close(); showToast('已确认危险操作样式；没有删除真实内容。'); });

  const menu = byId('action-menu');
  const menuTrigger = byId('menu-trigger');
  function closeMenu(restoreFocus = false) {
    menu.hidden = true; menuTrigger.setAttribute('aria-expanded', 'false');
    if (restoreFocus) menuTrigger.focus();
  }
  menuTrigger.addEventListener('click', () => {
    const opening = menu.hidden;
    menu.hidden = !opening; menuTrigger.setAttribute('aria-expanded', String(opening));
    if (opening) menu.querySelector('button').focus();
  });
  menu.addEventListener('keydown', event => {
    const buttons = [...menu.querySelectorAll('button')];
    const index = buttons.indexOf(document.activeElement);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault(); buttons[(index + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length].focus();
    }
  });
  document.addEventListener('keydown', event => { if (event.key === 'Escape' && !menu.hidden) { event.preventDefault(); closeMenu(true); } });
  document.addEventListener('click', event => { if (!event.target.closest('.ul-menu-anchor')) closeMenu(false); });
  document.addEventListener('focusin', event => { if (!event.target.closest('.ul-menu-anchor')) closeMenu(false); });
  menu.querySelectorAll('[data-menu-action]').forEach(button => button.addEventListener('click', () => {
    closeMenu(true); showToast(button.dataset.menuAction);
  }));

  const records = [
    { id: 'principles', title: '设计原则', kind: '文档', time: '今天 10:24', icon: 'file', favorite: false, lines: ['让内容自然呈现。', '保持一致的节奏。', '让操作靠近内容。'] },
    { id: 'notes', title: '产品笔记', kind: '文档', time: '昨天', icon: 'file', favorite: false, lines: ['记录当前任务。', '保留关键决定。', '让下一步清晰可见。'] },
    { id: 'reading', title: '阅读清单', kind: '清单', time: '12 项', icon: 'file', favorite: true, lines: ['待阅读 8 项。', '已完成 4 项。', '按自己的节奏继续。'] },
    { id: 'inspiration', title: '灵感收集', kind: '文件夹', time: '8 项', icon: 'folder', favorite: false, lines: ['收集值得再次查看的内容。', '保持简单的分类。'] }
  ];
  let selectedId = records[0].id;
  let filter = 'all';
  function visibleRecords() {
    const query = byId('library-search').value.trim().toLocaleLowerCase('zh-CN');
    return records.filter(record => (filter === 'all' || record.kind === filter) && (!query || (record.title + record.kind).toLocaleLowerCase('zh-CN').includes(query)));
  }
  function updatePreview(record) {
    byId('preview-title').textContent = record ? record.title : '暂无预览';
    byId('preview-meta').textContent = record ? record.kind + ' · ' + record.time : '选择内容后查看详情';
    byId('preview-copy').replaceChildren(...(record ? record.lines.map(line => el('p', '', line)) : []));
    byId('open-preview').disabled = !record;
  }
  function renderLibrary() {
    const visible = visibleRecords();
    if (!visible.some(record => record.id === selectedId)) selectedId = visible[0]?.id ?? null;
    byId('library-rows').replaceChildren(...visible.map(record => {
      const row = el('div', 'ul-row' + (record.id === selectedId ? ' selected' : ''));
      const open = el('button', 'ul-row-select');
      open.type = 'button'; open.setAttribute('aria-pressed', String(record.id === selectedId));
      open.setAttribute('aria-label', '预览' + record.title);
      const copy = el('span', 'ul-row-copy');
      copy.append(el('span', 'ul-row-title', record.title), el('span', 'ul-row-meta', record.kind + ' · ' + record.time));
      copy.querySelectorAll('span').forEach(node => { node.style.display = 'block'; });
      open.append(icon(record.icon), copy);
      open.addEventListener('click', () => {
        selectedId = record.id; renderLibrary();
        byId('library-rows').querySelector(`[data-record="${record.id}"]`).focus();
        announce('已选择' + record.title + '，预览已更新');
      });
      open.dataset.record = record.id;
      const favorite = el('button', 'ul-icon-button');
      favorite.type = 'button'; favorite.append(icon('star')); favorite.setAttribute('aria-label', '收藏' + record.title); favorite.setAttribute('aria-pressed', String(record.favorite));
      favorite.addEventListener('click', () => {
        record.favorite = !record.favorite;
        favorite.setAttribute('aria-pressed', String(record.favorite));
        announce(record.title + (record.favorite ? '已收藏' : '已取消收藏'));
      });
      row.append(open, favorite); return row;
    }));
    byId('library-empty').hidden = visible.length !== 0;
    byId('library-count').textContent = visible.length + ' 项内容';
    updatePreview(visible.find(record => record.id === selectedId));
  }
  byId('library-search').addEventListener('input', renderLibrary);
  const tabs = [...byId('library-tabs').querySelectorAll('[role="tab"]')];
  function activateTab(tab, moveFocus) {
    tabs.forEach(item => { const active = item === tab; item.setAttribute('aria-selected', String(active)); item.tabIndex = active ? 0 : -1; });
    byId('library-panel').setAttribute('aria-labelledby', tab.id);
    filter = tab.dataset.filter; renderLibrary();
    if (moveFocus) tab.focus();
  }
  tabs.forEach((tab, index) => {
    tab.addEventListener('click', () => activateTab(tab, false));
    tab.addEventListener('keydown', event => {
      let next;
      if (event.key === 'ArrowRight') next = (index + 1) % tabs.length;
      if (event.key === 'ArrowLeft') next = (index - 1 + tabs.length) % tabs.length;
      if (event.key === 'Home') next = 0;
      if (event.key === 'End') next = tabs.length - 1;
      if (next !== undefined) { event.preventDefault(); activateTab(tabs[next], true); }
    });
  });
  byId('clear-search').addEventListener('click', () => { byId('library-search').value = ''; activateTab(tabs[0], false); byId('library-search').focus(); });
  byId('new-form').addEventListener('submit', event => {
    event.preventDefault();
    const field = byId('new-name'); const title = field.value.trim();
    if (!title) { field.setAttribute('aria-invalid', 'true'); byId('new-error').hidden = false; field.focus(); return; }
    const record = { id: 'demo-' + Date.now(), title, kind: '文档', time: '刚刚', icon: 'file', favorite: false, lines: ['这是刚创建的本页示例。', '刷新后恢复初始内容。'] };
    records.unshift(record); selectedId = record.id;
    byId('library-search').value = ''; activateTab(tabs[0], false);
    byId('new-dialog').close(); byId('new-form').reset(); showToast('已在本页新建“' + title + '”。');
  });
  byId('new-name').addEventListener('input', event => {
    if (event.target.value.trim()) { event.target.removeAttribute('aria-invalid'); byId('new-error').hidden = true; }
  });
  byId('open-preview').addEventListener('click', event => {
    const record = records.find(item => item.id === selectedId); if (!record) return;
    byId('detail-title').textContent = record.title;
    byId('detail-copy').replaceChildren(...record.lines.map(line => el('p', '', line)));
    openDialog(byId('detail-dialog'), event.currentTarget);
  });
  renderLibrary();

  let sortAscending = true;
  function sortTable() {
    const tbody = byId('table-body');
    const rows = [...tbody.rows].sort((a, b) => a.cells[0].textContent.localeCompare(b.cells[0].textContent, 'zh-CN') * (sortAscending ? 1 : -1));
    tbody.replaceChildren(...rows);
    byId('sort-heading').setAttribute('aria-sort', sortAscending ? 'ascending' : 'descending');
    byId('sort-symbol').textContent = sortAscending ? '↑' : '↓';
  }
  byId('sort-table').addEventListener('click', () => { sortAscending = !sortAscending; sortTable(); announce('名称已按' + (sortAscending ? '升序' : '降序') + '排列'); });
  sortTable();
  async function simulateSave(button, label) {
    button.style.minWidth = button.offsetWidth + 'px'; button.disabled = true; button.setAttribute('aria-busy', 'true');
    button.replaceChildren(icon('clock'), document.createTextNode('处理中'));
    await new Promise(resolve => setTimeout(resolve, 900));
    button.textContent = label; button.disabled = false; button.removeAttribute('aria-busy');
    showToast('示例处理完成。没有发送网络请求。');
  }
  byId('save-demo').addEventListener('click', event => simulateSave(event.currentTarget, '保存示例'));
  byId('retry-demo').addEventListener('click', event => simulateSave(event.currentTarget, '重试示例'));
  byId('toast-demo').addEventListener('click', () => showToast('已保存示例。此反馈可手动关闭。'));
})();
