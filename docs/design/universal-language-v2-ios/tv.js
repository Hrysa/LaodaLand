/* Neutral TV controls: focus, selection, feedback and modal restoration only. */
(() => {
  const items = [...document.querySelectorAll('[data-focus-row]')];
  const dialog = document.getElementById('tv-dialog');
  const primary = document.getElementById('tv-primary');
  let returnTarget = primary;
  function showDialog(title, invoker) {
    returnTarget = invoker;
    document.getElementById('tv-dialog-title').textContent = title;
    dialog.showModal();
  }
  primary.addEventListener('click', () => showDialog('浮层状态示例', primary));
  document.getElementById('tv-secondary').addEventListener('click', () => {
    document.getElementById('tv-feedback').textContent = '✓ 示例操作完成，没有执行应用任务。';
  });
  document.querySelectorAll('[data-detail]').forEach(button => button.addEventListener('click', () => showDialog(button.dataset.detail, button)));
  document.getElementById('tv-close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => returnTarget.focus());
  document.querySelectorAll('[data-choice]').forEach(button => button.addEventListener('click', () => {
    document.querySelectorAll('[data-choice]').forEach(choice => choice.setAttribute('aria-pressed', String(choice === button)));
    document.getElementById('tv-selection').textContent = '已选：选项' + button.dataset.choice + '。焦点移动不改变选择，确认后生效。';
  }));
  const theme = document.getElementById('tv-theme');
  theme.addEventListener('click', () => {
    const dark = document.documentElement.dataset.theme !== 'dark';
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    theme.textContent = dark ? '浅色外观' : '深色外观';
    theme.setAttribute('aria-pressed', String(dark));
  });
  document.addEventListener('keydown', event => {
    if (dialog.open) {
      if (event.key === 'Backspace') { event.preventDefault(); dialog.close(); }
      return;
    }
    const current = document.activeElement;
    if (!items.includes(current)) return;
    if (event.key === 'Escape' || event.key === 'Backspace') {
      event.preventDefault(); primary.focus(); return;
    }
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) return;
    event.preventDefault();
    const row = Number(current.dataset.focusRow);
    let target;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      const peers = items.filter(item => Number(item.dataset.focusRow) === row);
      const index = peers.indexOf(current) + (event.key === 'ArrowRight' ? 1 : -1);
      target = peers[Math.max(0, Math.min(peers.length - 1, index))];
    } else {
      const nextRow = row + (event.key === 'ArrowDown' ? 1 : -1);
      const box = current.getBoundingClientRect();
      const center = box.left + box.width / 2;
      const distance = element => {
        const rect = element.getBoundingClientRect();
        return Math.abs(rect.left + rect.width / 2 - center);
      };
      target = items.filter(item => Number(item.dataset.focusRow) === nextRow).sort((a, b) => distance(a) - distance(b))[0];
    }
    if (target) { target.focus(); target.scrollIntoView({block: 'nearest', inline: 'nearest'}); }
  });
  primary.focus({preventScroll: true});
})();
