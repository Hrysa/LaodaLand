/* Local mobile-scale controls; no application state or network requests. */
(() => {
  document.getElementById('mobile-theme').addEventListener('change', event => {
    document.documentElement.dataset.theme = event.target.value;
  });
  const showCompleted = document.getElementById('show-completed');
  const syncCompleted = () => {
    document.getElementById('completed-item').hidden = !showCompleted.checked;
  };
  showCompleted.addEventListener('change', syncCompleted);
  syncCompleted();
  document.getElementById('mobile-form').addEventListener('submit', event => {
    event.preventDefault();
    document.getElementById('mobile-feedback').textContent = '✓ 示例已确认，没有提交应用数据。';
  });
})();
