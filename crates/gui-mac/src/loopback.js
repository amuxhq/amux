// Runs in every frame before the page's own scripts, and tells of each
// request the page makes to a literal loopback address: those reach this
// device whatever proxy the page has. It only watches; what the page asks for
// still goes where it was going.
(() => {
  const literal = (raw) => {
    try {
      const host = new URL(raw, location.href).hostname;
      return host === 'localhost' || host === '[::1]' || host === '::1'
        || host === '0.0.0.0' || /^127\.\d+\.\d+\.\d+$/.test(host);
    } catch { return false; }
  };
  const tell = (raw) => {
    if (!raw || !literal(raw)) return;
    try { window.webkit.messageHandlers.loopback.postMessage(new URL(raw, location.href).host); } catch {}
  };
  const fetched = window.fetch;
  if (fetched) {
    window.fetch = function (input, init) {
      tell(typeof input === 'string' ? input : (input && input.url) || String(input));
      return fetched.apply(this, arguments);
    };
  }
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url) {
    tell(String(url));
    return open.apply(this, arguments);
  };
  const wrap = (name) => {
    if (!window[name]) return;
    window[name] = new Proxy(window[name], {
      construct(target, args, made) {
        tell(String(args[0]));
        return Reflect.construct(target, args, made);
      },
    });
  };
  wrap('WebSocket');
  wrap('EventSource');
  window.addEventListener('error', (event) => {
    const target = event.target;
    if (target && target !== window) tell(target.src || target.href || '');
  }, true);
})();
