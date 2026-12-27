(() => {
  // ../../packages/shrike/extensions/phone.ts
  var W = 360;
  var H = 640;
  shrike.log("phone app extension loaded (TypeScript)");
  var wasOpen = false;
  shrike.onTick(() => {
    const open = shrike.phone.open();
    if (open && !wasOpen) {
      shrike.toast("Test toast from the phone app", "info");
    }
    wasOpen = open;
    if (!open) return;
    const vp = shrike.ui.viewport();
    const vw = vp[0] ?? 0;
    const vh = vp[1] ?? 0;
    if (vw <= 0 || vh <= 0) return;
    const x = (vw - W) / 2;
    const y = (vh - H) / 2;
    shrike.ui.rect(x, y, W, H, 0.04, 0.05, 0.07, 0.94, 18);
    shrike.ui.rect(x + 24, y + 76, W - 48, 2, 0.25, 0.3, 0.4, 1, 0);
    shrike.ui.text(x + 28, y + 28, "Shrike Core (TS)", 28, 1, 1, 1, 1, 0, 2);
    shrike.ui.text(x + 28, y + 104, "Hello World", 22, 0.85, 0.9, 1, 1, 0, 1);
    shrike.ui.text(x + 28, y + 148, "Test app \xB7 Core 0.1.0", 16, 0.6, 0.65, 0.75, 1, 0, 0);
    shrike.ui.text(x + 28, y + 190, "Opening this app fires a test toast", 14, 0.5, 0.55, 0.65, 1, 0, 0);
  });
})();
