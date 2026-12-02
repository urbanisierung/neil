// Theme (before paint) and Windows tab preselect. Copy buttons and tabs come from cascivo.
(function () {
  var root = document.documentElement;
  var stored = null;
  try { stored = localStorage.getItem('neil-theme'); } catch (e) {}
  if (stored === 'light' || stored === 'dark') root.setAttribute('data-theme', stored);
  function current() {
    return root.getAttribute('data-theme') || (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark');
  }
  document.addEventListener('DOMContentLoaded', function () {
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.addEventListener('click', function () {
        var next = current() === 'dark' ? 'light' : 'dark';
        root.setAttribute('data-theme', next);
        try { localStorage.setItem('neil-theme', next); } catch (e) {}
      });
    });
    if (/Win/i.test(navigator.platform || navigator.userAgent)) {
      document.querySelectorAll('[role="tab"][data-value^="windows"]').forEach(function (t) { t.click(); });
    }
  });
})();
