// TV capability flags, filled in once by the layout's onMount.
export const device = $state({
  isTv: false,
});

export function initDevice() {
  const isTv = !!window.FrameMateAndroid?.isTelevision?.();
  device.isTv = isTv;
  document.body.classList.toggle("tv", isTv);
}