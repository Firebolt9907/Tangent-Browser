/**
 * Tangent Unpacked Add-on Loader — background bridge.
 *
 * Waits on a native port for unpacked extension directory paths staged by the Android host, and
 * forwards them to the privileged parent `tempAddonLoader` experiment API (`AddonManager.installTemporaryAddon`).
 * Temporary installs live only in memory until Gecko restarts.
 */
(function () {
  'use strict';

  // Must match TempAddonLoader.PORT_NAME.
  var PORT_NAME = 'TangentTempAddonLoader';
  var port = null;
  var reconnectAttempts = 0;

  function postSafe(payload) {
    if (!port) return;
    try {
      port.postMessage(payload);
    } catch (e) {
      /* port closed while async install was in flight */
    }
  }

  function handleMessage(msg) {
    if (!msg || msg.type !== 'installTemporary') return;
    reconnectAttempts = 0;
    var requestId = msg.requestId;
    var path = msg.path;
    if (!browser.tempAddonLoader || typeof browser.tempAddonLoader.installTemporaryAddon !== 'function') {
      postSafe({
        type: 'installTemporaryResult',
        requestId: requestId,
        ok: false,
        error: 'Temporary add-on loader API unavailable',
      });
      return;
    }
    browser.tempAddonLoader.installTemporaryAddon(path).then(
      function (res) {
        postSafe({
          type: 'installTemporaryResult',
          requestId: requestId,
          ok: !!(res && res.ok),
          id: res && res.id ? res.id : null,
          name: res && res.name ? res.name : null,
          version: res && res.version ? res.version : null,
          error: res && res.error ? res.error : null,
        });
      },
      function (err) {
        postSafe({
          type: 'installTemporaryResult',
          requestId: requestId,
          ok: false,
          error: (err && err.message) ? err.message : String(err),
        });
      }
    );
  }

  function connect() {
    if (typeof browser === 'undefined' || !browser.runtime || !browser.runtime.connectNative) return;
    try {
      port = browser.runtime.connectNative(PORT_NAME);
    } catch (e) {
      return;
    }
    port.onMessage.addListener(handleMessage);
    port.onDisconnect.addListener(function () {
      port = null;
      if (reconnectAttempts >= 3) return;
      var delayMs = 250 * Math.pow(4, reconnectAttempts);
      reconnectAttempts++;
      setTimeout(connect, delayMs);
    });
  }

  connect();
})();
