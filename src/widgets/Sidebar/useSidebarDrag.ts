import { useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { useSidebarLayout, type SidebarItemId, type SidebarZone } from "../../shared/model/sidebarLayout";

const DRAG_THRESHOLD_PX = 6;
const IGNORE_TARGET_SELECTOR = "[draggable='true'], [data-api-copy], [data-new-folder], [data-folder], [data-view], [data-pinned], [data-show-more]";

/** Live real-time pointer drag-reordering across Top and Bottom sidebar zones. */
export function useSidebarDrag(sidebarRef: React.RefObject<HTMLElement | null>) {
  const [draggingId, setDraggingId] = useState<SidebarItemId | null>(null);
  const draggingIdRef = useRef<SidebarItemId | null>(null);

  const onItemPointerDown = (id: SidebarItemId, e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.altKey) return;
    const target = e.target as HTMLElement | null;
    if (!target || target.closest(IGNORE_TARGET_SELECTOR)) return;

    const startX = e.clientX;
    const startY = e.clientY;
    const storeSnapshot = useSidebarLayout.getState();
    const initialTop = [...storeSnapshot.topOrder];
    const initialBottom = [...storeSnapshot.bottomOrder];
    let active = false;

    const suppressNextClick = () => {
      const cancelClick = (clickEvent: MouseEvent) => {
        clickEvent.preventDefault();
        clickEvent.stopPropagation();
      };
      window.addEventListener("click", cancelClick, { capture: true, once: true });
      setTimeout(() => window.removeEventListener("click", cancelClick, { capture: true }), 80);
    };

    const resolveDropPosition = (clientY: number): { zone: SidebarZone; index: number } => {
      const root = sidebarRef.current;
      if (!root) return { zone: "top", index: 0 };
      const bottomEl = root.querySelector<HTMLElement>("[data-sidebar-zone='bottom']");
      const bottomRect = bottomEl?.getBoundingClientRect();
      const zone: SidebarZone = bottomRect && clientY >= bottomRect.top - 10 ? "bottom" : "top";
      const zoneSelectors = zone === "top" ? "[data-sidebar-zone='top'] [data-sidebar-item]" : "[data-sidebar-zone='bottom'] [data-sidebar-item]";
      const items = Array.from(root.querySelectorAll<HTMLElement>(zoneSelectors))
        .filter((el) => el.dataset.sidebarItem !== id);
      let index = items.length;
      for (let i = 0; i < items.length; i++) {
        const rect = items[i].getBoundingClientRect();
        if (clientY < rect.top + rect.height / 2) {
          index = i;
          break;
        }
      }
      // Convert visible index in the target zone into full order list index
      const state = useSidebarLayout.getState();
      const zoneOrder = (zone === "top" ? state.topOrder : state.bottomOrder).filter((item) => item !== id);
      if (index >= items.length) {
        if (items.length === 0) return { zone, index: 0 };
        const lastVisibleId = items[items.length - 1].dataset.sidebarItem as SidebarItemId;
        const pos = zoneOrder.indexOf(lastVisibleId);
        return { zone, index: pos === -1 ? zoneOrder.length : pos + 1 };
      }
      const beforeId = items[index].dataset.sidebarItem as SidebarItemId;
      const beforePos = zoneOrder.indexOf(beforeId);
      return { zone, index: beforePos === -1 ? zoneOrder.length : beforePos };
    };

    const onMove = (moveEvent: PointerEvent) => {
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;
      if (!active) {
        if (Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
        active = true;
        draggingIdRef.current = id;
        setDraggingId(id);
        window.getSelection()?.removeAllRanges();
      }
      moveEvent.preventDefault();
      const { zone, index } = resolveDropPosition(moveEvent.clientY);
      useSidebarLayout.getState().moveItem(id, zone, index);
    };

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("keydown", onKeyDown);
      if (draggingIdRef.current === id) {
        draggingIdRef.current = null;
        setDraggingId(null);
      }
    };

    const onUp = () => {
      if (active) {
        const state = useSidebarLayout.getState();
        state.setOrder(state.topOrder, state.bottomOrder);
        suppressNextClick();
      }
      cleanup();
    };

    const onCancel = () => {
      if (active) {
        useSidebarLayout.getState().setOrder(initialTop, initialBottom);
      }
      cleanup();
    };

    const onKeyDown = (keyEvent: KeyboardEvent) => {
      if (keyEvent.key === "Escape" && active) {
        keyEvent.preventDefault();
        onCancel();
      }
    };

    window.addEventListener("pointermove", onMove, { passive: false });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("keydown", onKeyDown);
  };

  return { draggingId, onItemPointerDown };
}
