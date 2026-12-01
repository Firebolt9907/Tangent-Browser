/* global ExtensionAPI, ChromeUtils */
"use strict";

this.tempAddonLoader = class extends ExtensionAPI {
  getAPI() {
    return {
      tempAddonLoader: {
        async installTemporaryAddon(path) {
          try {
            const { AddonManager } = ChromeUtils.importESModule(
              "resource://gre/modules/AddonManager.sys.mjs",
              { global: "shared" }
            );
            const { FileUtils } = ChromeUtils.importESModule(
              "resource://gre/modules/FileUtils.sys.mjs",
              { global: "contextual" }
            );
            const file = new FileUtils.File(path);
            if (!file.exists()) {
              return { ok: false, error: "Extension directory does not exist" };
            }
            const addon = await AddonManager.installTemporaryAddon(file);
            return {
              ok: true,
              id: addon.id || "",
              name: addon.name || addon.id || "",
              version: addon.version || "",
            };
          } catch (error) {
            let message = (error && error.message) ? error.message : String(error);
            if (error && Array.isArray(error.additionalErrors) && error.additionalErrors.length) {
              message += ": " + error.additionalErrors.join("; ");
            }
            return { ok: false, error: message };
          }
        },
      },
    };
  }
};
