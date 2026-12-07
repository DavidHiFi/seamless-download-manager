# Firefox install (Zen and other Firefox-based browsers)

The build makes two packages in `extension\dist\`:

- `seamless-download-manager.xpi` — Firefox and Firefox-based browsers (Zen, Waterfox, LibreWolf, Floorp, and similar).
- `seamless-download-manager-chromium.zip` — Chrome, Edge, Helium and other Chromium browsers.

## Before you install

1. Run `extension\build.ps1` in PowerShell. Both packages land in `extension\dist\`.
2. Start the Seamless app once. On its first run it sets up the small helper the extension talks to, for both browser families. Leave Port and Key empty in the extension settings so that handover works by itself.

## Install in Zen (temporary)

A temporary add-on lasts until the browser closes; load it again after a restart.

1. Open Zen and go to `about:debugging#/runtime/this-firefox` (Zen uses the same debug page).
2. Click **Load Temporary Add-on…**.
3. Pick `extension\dist\seamless-download-manager.xpi`.
4. The Seamless icon appears in the toolbar. Use the Test button in the extension settings to confirm the connection.

## Install permanently

Ordinary Firefox checks add-on signatures. To install an unsigned .xpi for good, use a browser build that lets you turn that check off:

1. In `about:config`, set `xpinstall.signatures.required` to `false` (works on Firefox Developer Edition, Nightly and ESR, and on forks that allow the change).
2. Open `about:addons`, open the gear menu, choose **Install Add-on From File…** and pick the .xpi.

On a plain Firefox release without that change, use the temporary route above.

## Notes

- The Firefox package is a Manifest V2 extension. Firefox allows request blocking there, so downloads are caught at the same moment as in Chromium browsers, and the page buttons, right-click menu and hand-off of finished browser downloads all work the same.
- If the extension reports the helper is missing: start Seamless once, wait a few seconds, then press Test in the extension settings.
- The helper registration covers Firefox by itself: the app writes its own entry for Firefox and accepts the Firefox extension id (`sdm@seamless.local`). Nothing extra to install by hand.
