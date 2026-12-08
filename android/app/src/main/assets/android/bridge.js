// The Android side of the answer page shared with the iPhone (ios/WispStudy/Web): answer.js posts to
// `window.webkit.messageHandlers`, which here hands each message to the app's `WispAndroid` object.
(function () {
  'use strict';
  const app = window.WispAndroid;
  if (!app) return;
  const handler = (send) => ({ postMessage: (value) => send(value) });
  window.webkit = {
    messageHandlers: {
      height: handler((v) => app.height(Number(v) || 0)),
      link: handler((v) => app.link(String(v || ''))),
      ready: handler(() => app.ready()),
    },
  };
})();
