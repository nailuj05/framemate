// The same frontend runs in the Android app and in the desktop window (Flatpak).

/** Phone or tablet: has the QR scanner plugin and updates through the APK. */
export const isMobile = typeof navigator !== "undefined" && /Android|iPhone|iPad/i.test(navigator.userAgent);
