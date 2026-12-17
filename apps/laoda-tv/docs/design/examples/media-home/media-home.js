/* TV focus example: deterministic neighbors, native buttons, no remote services. */
(() => {
  const dialog = document.getElementById('tv-dialog');
  const items = [...document.querySelectorAll('[data-focus-row]')];
  let returnTarget;
  function showDetail(title, invoker) {
    returnTarget = invoker;
    document.getElementById('tv-dialog-title').textContent = title;
    dialog.showModal();
  }
  document.querySelectorAll('[data-title]').forEach(button => button.addEventListener('click', () => showDetail(button.dataset.title, button)));
  document.getElementById('tv-close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => returnTarget?.focus());
  document.getElementById('tv-continue').addEventListener('click', () => document.querySelector('[data-title]').focus());
  const theme = document.getElementById('tv-theme');
  theme.addEventListener('click', () => {
    const dark = document.documentElement.dataset.theme !== 'dark';
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    theme.textContent = dark ? '浅色外观' : '深色外观';
    theme.setAttribute('aria-pressed', String(dark));
  });
  document.querySelectorAll('[data-tab]').forEach(button => button.addEventListener('click', () => {
    document.querySelectorAll('[data-tab]').forEach(tab => {
      if (tab === button) tab.setAttribute('aria-current', 'page'); else tab.removeAttribute('aria-current');
    });
    document.getElementById('tv-section').textContent = button.dataset.tab + ' · 空间示例';
    document.getElementById('tv-library-title').textContent = {精选:'慢慢发现',片库:'全部内容',收藏:'收藏示例'}[button.dataset.tab];
  }));
  document.addEventListener('keydown', event => {
    if (dialog.open) {
      if (event.key === 'Backspace') { event.preventDefault(); dialog.close(); }
      return;
    }
    const current = document.activeElement;
    if (!items.includes(current)) return;
    if (event.key === 'Escape' || event.key === 'Backspace') {
      event.preventDefault(); document.querySelector('[data-tab][aria-current]').focus(); return;
    }
    if (!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(event.key)) return;
    event.preventDefault();
    const row = Number(current.dataset.focusRow);
    let target;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      const peers = items.filter(item => Number(item.dataset.focusRow) === row);
      const index = peers.indexOf(current) + (event.key === 'ArrowRight' ? 1 : -1);
      target = peers[Math.max(0, Math.min(peers.length - 1, index))];
    } else {
      const nextRow = row + (event.key === 'ArrowDown' ? 1 : -1);
      const center = current.getBoundingClientRect().left + current.getBoundingClientRect().width / 2;
      target = items.filter(item => Number(item.dataset.focusRow) === nextRow).sort((a,b) => {
        const distance = el => Math.abs(el.getBoundingClientRect().left + el.getBoundingClientRect().width / 2 - center);
        return distance(a) - distance(b);
      })[0];
    }
    if (target) { target.focus(); target.scrollIntoView({block:'nearest',inline:'nearest'}); }
  });
  // A visible initial remote focus; pointer users can still interact normally.
  document.querySelector('[data-tab][aria-current]').focus({preventScroll:true});
})();
