// Applies the saved Kronos theme before first paint (external file so the CSP needs no
// 'unsafe-inline'). Identical in every app; source: KronosUI/template/web/static/theme-init.js
(function () {
  var themes = ['true-dark', 'dark', 'light'];
  var legacy = { 'cf-dark': 'true-dark', 'cf-light': 'light', 'unifi-dark': 'dark', 'unifi-light': 'light' };
  var theme = 'true-dark';
  try {
    var m = document.cookie.match(/(?:^|; )aelytud_theme=([^;]+)/);
    var v = (m && decodeURIComponent(m[1])) || localStorage.getItem('aelytud_theme');
    if (v && legacy[v]) v = legacy[v];
    if (!v && window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches) v = 'light';
    if (themes.indexOf(v) >= 0) theme = v;
  } catch (_) {
    // storage disabled: keep the default
  }
  document.documentElement.dataset.theme = theme;
})();
