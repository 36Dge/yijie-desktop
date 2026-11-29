import { shallowRef, watch } from "vue";
import { readCredits, type CreditView } from "../api/turn-credits";

type RevisionListener = (revision: number) => void;
const revisionListeners = new Map<string, Set<RevisionListener>>();

// One account read covers every settled footer in the same open chat.
// A late receipt or child allocation advances the account revision.
function onAccountRevision(context: string, listener: RevisionListener) {
  let listeners = revisionListeners.get(context);
  if (!listeners) {
    const group = new Set<RevisionListener>();
    revisionListeners.set(context, group);
    listeners = group;
    const poll = async () => {
      if (revisionListeners.get(context) !== group) return;
      try {
        const account = await readCredits(context, null);
        for (const notify of group) notify(account.revision);
      } catch {
        // Keep displaying the last read amount until a revision can be verified.
      }
      if (revisionListeners.get(context) === group) setTimeout(() => void poll(), 5000);
    };
    setTimeout(() => void poll(), 5000);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) revisionListeners.delete(context);
  };
}

export function useTurnCredits(source: () => readonly [string, string | null, string | null] | null) {
  const view = shallowRef<CreditView | null>(null);
  const failed = shallowRef(false);
  watch(source, (target, _, onCleanup) => {
    view.value = null;
    failed.value = false;
    if (!target) return;
    const [context, session, turn] = target;
    let live = true;
    let fetching = false;
    let delay = 1500;
    let timer: ReturnType<typeof setTimeout>;
    let unsubscribe: (() => void) | undefined;
    onCleanup(() => {
      live = false;
      clearTimeout(timer);
      unsubscribe?.();
    });
    async function refresh() {
      if (!live || fetching) return;
      fetching = true;
      try {
        const result = await readCredits(context, session && turn ? {sessionId:session, turnId:turn} : null);
        if (!live) return;
        if (!view.value || result.revision >= view.value.revision) view.value = result;
        failed.value = false;
        if (turn && result.state !== "pending") {
          if (!unsubscribe) {
            unsubscribe = onAccountRevision(context, revision => {
              if (view.value && revision > view.value.revision) void refresh();
            });
          }
          return;
        }
      } catch {
        if (!live) return;
        failed.value = true;
      } finally {
        fetching = false;
      }
      clearTimeout(timer);
      timer = setTimeout(() => void refresh(), delay);
      delay = Math.min(turn ? 15000 : 3000, delay * 2);
    }
    void refresh();
  }, {immediate:true});
  return {view, failed};
}
