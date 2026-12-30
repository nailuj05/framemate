// TV capability flags, filled in once by the layout's onMount.
export const device = $state({
  isTv: false,
});

export function initDevice() {
  device.isTv = !!window.FrameMateAndroid?.isTelevision?.();
}