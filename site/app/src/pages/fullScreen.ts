/** Full screen, as the desktop's: Now Playing alone; the player bar comes with the pointer. */
export function fullScreen() {
  if (document.fullscreenElement) void document.exitFullscreen();
  else void document.documentElement.requestFullscreen?.().catch(() => {});
}
