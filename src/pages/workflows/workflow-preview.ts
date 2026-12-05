import { nextTick } from "vue";
import type { Router } from "vue-router";
import type { components } from "../../domain/workflow-local.generated";

export type WorkflowPreviewInput = components["schemas"]["CreateInput"];

// Hand off the form exactly once. The browser history contains only an opaque
// route ID, so Back, refresh and another account cannot restore an old draft.
const opening = new WeakMap<Router, { id: string; input: WorkflowPreviewInput }>();

export async function enterWorkflowPreview(router: Router, input: WorkflowPreviewInput) {
  const id = crypto.randomUUID();
  opening.set(router, { id, input });
  try {
    const failure = await router.push({ name: "workflow-editor", params: { workflowId: id } });
    await nextTick();
    return !failure && router.currentRoute.value.params.workflowId === id;
  } finally {
    if (opening.get(router)?.id === id) opening.delete(router);
  }
}

export function takeWorkflowPreview(router: Router, id: string) {
  const draft = opening.get(router);
  if (draft?.id !== id) return;
  opening.delete(router);
  return draft.input;
}

const channel = import.meta.env.VITE_YIJIE_ENV;
export const previewEditorOrigin = channel === "production" ? "https://api.foryj.com"
  : channel === "staging" ? "https://api-staging.foryj.com"
  : import.meta.env.VITE_YIJIE_LOCAL_PROFILE === "demo_fast" ? "http://127.0.0.1:18888" : "https://localhost:19443";
