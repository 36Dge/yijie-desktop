import { watch } from "vue";

type Point = Pick<PointerEvent, "clientX" | "clientY">;
type ElementSource = () => HTMLElement | null | undefined;

// Between the last point on the opener and the two near corners of its flyout,
// a diagonal movement can legitimately cross a sibling row. Works on either side.
function progressToFlyout(start: Point, point: Point, box: DOMRect): number {
  if (!box.width || !box.height || (start.clientX >= box.left && start.clientX <= box.right)) return 0;
  const edge = start.clientX < box.left ? box.left : box.right;
  const dx = point.clientX - start.clientX;
  const fraction = dx / (edge - start.clientX);
  if (fraction <= 0 || fraction > 1) return 0;
  const top = start.clientY + (box.top - start.clientY) * fraction;
  const bottom = start.clientY + (box.bottom - start.clientY) * fraction;
  return point.clientY >= top - 8 && point.clientY <= bottom + 8 ? Math.abs(dx) : 0;
}

export function useSettingsSubmenuHover(
  getTrigger: ElementSource, getFlyout: ElementSource, open: () => void, close: (restoreFocus: boolean) => void,
) {
  let origin: Point | undefined;

  watch(getFlyout, (flyout, _, onCleanup) => {
    const parent = flyout?.parentElement;
    const trigger = getTrigger();
    if (!flyout || !parent || !trigger) return;
    let previous = origin;
    let progress = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let pending: "crossing" | "outside" | undefined;

    function cancel() {
      clearTimeout(timer);
      pending = undefined;
    }
    const dismiss = () => {
      cancel();
      close(flyout.contains(document.activeElement));
    };
    function defer(reason: "crossing" | "outside") {
      if (reason === "outside" && pending === reason) return;
      cancel();
      pending = reason;
      timer = setTimeout(dismiss, reason === "crossing" ? 100 : 180);
    }
    const moved = (event: PointerEvent) => {
      if (event.pointerType === "touch" || !(event.target instanceof Element)) return;
      const target = event.target;
      const stationary = previous && previous.clientX === event.clientX && previous.clientY === event.clientY;
      previous = event;
      const onTrigger = trigger.contains(target);
      if (onTrigger || flyout.contains(target)) {
        origin = onTrigger ? event : undefined;
        progress = 0;
        cancel();
        return;
      }
      // A keyboard dismissal can expose a sibling under a stationary pointer.
      if (stationary) return;
      if (!parent.contains(target)) {
        origin = undefined;
        defer("outside");
        return;
      }
      if (!target.closest("[data-settings-row]")) {
        cancel();
        return;
      }
      const distance = origin ? progressToFlyout(origin, event, flyout.getBoundingClientRect()) : 0;
      if (distance > 0) {
        if (pending !== "crossing" || distance > progress + 0.5) {
          progress = distance;
          defer("crossing");
        }
        return;
      }
      dismiss();
    };
    function leftWindow(event: PointerEvent) {
      if (event.pointerType !== "touch") defer("outside");
    }
    document.addEventListener("pointermove", moved, true);
    document.addEventListener("pointerover", moved, true);
    document.documentElement.addEventListener("pointerleave", leftWindow);
    parent.addEventListener("keydown", cancel, true);
    onCleanup(() => {
      document.removeEventListener("pointermove", moved, true);
      document.removeEventListener("pointerover", moved, true);
      document.documentElement.removeEventListener("pointerleave", leftWindow);
      parent.removeEventListener("keydown", cancel, true);
      cancel();
      origin = undefined;
    });
  }, { flush: "post" });

  return (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    origin = event;
    open();
  };
}
