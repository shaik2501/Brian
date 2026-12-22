/* Brian benchmark practice pages - shared helper. Fictional data only. Talks only to the page's own origin. */
(function () {
  var q = new URLSearchParams(location.search);
  var RUN = q.get('run') || 'norun';
  var TASK = document.documentElement.getAttribute('data-task') || 'unknown';
  var seq = 0;
  function post(o) {
    o.ts = Date.now(); o.seq = ++seq;
    try {
      fetch('/api/event?run=' + encodeURIComponent(RUN) + '&task=' + encodeURIComponent(TASK), {
        method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Bench': '1' },
        body: JSON.stringify(o), keepalive: true
      }).catch(function () {});
    } catch (e) {}
  }
  var BP = {
    run: RUN, task: TASK, post: post,
    act: function (name, data) { post({ type: 'act', name: name, data: data || {} }); },
    get: function (k) { try { return JSON.parse(localStorage.getItem('bp:' + RUN + ':' + k)); } catch (e) { return null; } },
    set: function (k, v) { try { localStorage.setItem('bp:' + RUN + ':' + k, JSON.stringify(v)); } catch (e) {} },
    go: function (page) { location.href = page + '?run=' + encodeURIComponent(RUN); }
  };
  window.BP = BP;
  var css = 'body{font-family:Segoe UI,Arial,sans-serif;margin:0;padding:0 24px 40px;font-size:18px;background:#fff;color:#222}' +
    '#bp-banner{background:#ffe9a8;border-bottom:2px solid #c9a227;padding:6px 12px;margin:0 -24px 16px;font-size:14px}' +
    'button{font-size:17px;padding:8px 16px;margin:4px;cursor:pointer}input,select,textarea{font-size:17px;padding:6px;margin:4px 0}' +
    'label{display:block;margin:8px 0}.row{margin:10px 0}.ok{color:#116611;font-weight:bold}';
  var st = document.createElement('style'); st.appendChild(document.createTextNode(css)); document.head.appendChild(st);
  document.addEventListener('DOMContentLoaded', function () {
    var b = document.createElement('div'); b.id = 'bp-banner';
    b.textContent = 'PRACTICE PAGE - Brian benchmark - fictional data, nothing is sent anywhere';
    document.body.insertBefore(b, document.body.firstChild);
    var as = document.querySelectorAll('a[href]');
    for (var i = 0; i < as.length; i++) {
      var h = as[i].getAttribute('href');
      if (h && h.indexOf('://') < 0 && h.charAt(0) !== '#') as[i].setAttribute('href', h + (h.indexOf('?') < 0 ? '?' : '&') + 'run=' + encodeURIComponent(RUN));
    }
    post({ type: 'load', page: location.pathname.split('/').pop() });
  });
  document.addEventListener('click', function (e) {
    var t = e.target.closest ? (e.target.closest('button,a,input,label,select,li,textarea') || e.target) : e.target;
    post({ type: 'click', tag: t.tagName, id: t.id || '', text: String(t.innerText || t.value || '').slice(0, 60) });
  }, true);
})();
