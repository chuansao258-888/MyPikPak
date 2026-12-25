// The double-click time and distance of Windows.
const TIME_MS = 500;
const DISTANCE_PX = 4;

/** UI-54: the first click of a double click opens the selection bar and lifts the notice, often to the place of
 *  the pointer. While a second click may come there, the pointer reaches what lies below them (selection-bar.css).
 *  A pointer that moves is on its way to a button, so it ends the wait. Returns the end of the wait. */
export function awaitSecondClick(): () => void {
  const root = document.documentElement;
  let [x, y] = [0, 0];
  const move = (event: PointerEvent) => {
    x += event.movementX;
    y += event.movementY;
    if (Math.hypot(x, y) > DISTANCE_PX) end();
  };
  const timer = window.setTimeout(end, TIME_MS);
  function end() {
    window.clearTimeout(timer);
    window.removeEventListener("pointermove", move, true);
    delete root.dataset.secondClick;
  }
  root.dataset.secondClick = "awaited";
  window.addEventListener("pointermove", move, true);
  return end;
}
