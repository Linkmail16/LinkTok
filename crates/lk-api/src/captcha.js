(function () {
  if (window.__lkStarted) return 'ya';
  window.__lkStarted = true;
  window.__lk = { state: 'loading' };
  document.documentElement.innerHTML =
    '<head><meta charset="utf-8"><title></title></head>' +
    '<body style="margin:0;background:#161616;color:#ddd;font-family:Segoe UI,sans-serif">' +
    '<div id="intro" dir="auto" style="padding:18px 22px;font-size:14px;line-height:1.4"></div><div id="captcha_container"></div></body>';
  document.title = __TITLE__;
  var intro = document.getElementById('intro');
  if (__EMBEDDED__) intro.remove(); else intro.textContent = __INTRO__;
  var s = document.createElement('script');
  s.src = __SDK__;
  s.onerror = function () { window.__lk = { state: 'error', msg: '' }; };
  s.onload = function () {
    try {
      if (__DRY__) {
        if (__HOLD__) document.addEventListener('mousedown', function (e) { document.body.style.background = e.isTrusted ? '#0a0' : '#a00'; });
        window.__lk = { state: typeof window.verifySDK.autoRender === 'function' ? (__HOLD__ ? 'shown' : 'ok') : 'error', msg: 'sin verifySDK' }; return; }
      window.verifySDK.autoRender({
        verify_data: __VERIFY__,
        commonOptions: __COMMON__,
        captchaOptions: {
          fp: __FP__, autoClose: true,
          successCb: function () { window.__lk = { state: 'ok' }; },
          closeCb: function () { if (window.__lk.state !== 'ok') window.__lk = { state: 'closed' }; }
        }
      });
      if (window.__lk.state === 'loading') window.__lk = { state: 'shown' };
    } catch (e) { window.__lk = { state: 'error', msg: String(e) }; }
  };
  document.head.appendChild(s);
  return 'ok';
})()
