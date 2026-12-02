// Theme (before paint), copy buttons, OS tab preselect. No dependencies.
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
    document.querySelectorAll('[data-copy]').forEach(function (b) {
      b.hidden = !navigator.clipboard;
      b.addEventListener('click', function () {
        var el = document.getElementById(b.getAttribute('data-copy'));
        navigator.clipboard.writeText(el.textContent.trim()).then(function () {
          var old = b.textContent;
          b.textContent = 'copied ✓';
          setTimeout(function () { b.textContent = old; }, 1600);
        });
      });
    });
    if (/Win/i.test(navigator.platform || navigator.userAgent)) {
      document.querySelectorAll('input[data-os="windows"]').forEach(function (i) { i.checked = true; });
    }
  });
})();
