// @vitest-environment happy-dom
import { h } from "vue";
import { NMessageProvider } from "naive-ui";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { createMemoryHistory, createRouter, RouterView } from "vue-router";
import { afterEach, expect, it, vi } from "vitest";
import WorkflowPage from "./WorkflowPage.vue";
import { MY_WORKFLOWS } from "../../domain/workflow-showcase";
import { workflowNativeClient as native } from "../../api/workflow-native-client";
let wrapper:VueWrapper;
afterEach(()=>{wrapper?.unmount();vi.restoreAllMocks();document.body.innerHTML="";});
async function setup() {
  const list = vi.spyOn(native, "list");
  const remove = vi.spyOn(native, "delete");
  const router = createRouter({ history: createMemoryHistory(), routes: [
    { path: "/workflows", name: "workflows", component: WorkflowPage },
  ] });
  await router.push("/workflows");
  wrapper = mount(NMessageProvider, { slots: { default: () => h(RouterView) }, attachTo: document.body, global: { plugins: [router] } });
  await flushPromises();
  return { router, list, remove };
}

it("keeps every example card on the list when Edit or Delete is selected", async () => {
  const { router, list, remove } = await setup();
  const cards = wrapper.findAll(".workflow-summary-card");
  expect(cards).toHaveLength(MY_WORKFLOWS.length);
  for (const action of ["编辑", "删除"]) {
    await cards[0]!.get(".workflow-summary-card__more").trigger("click");
    await flushPromises();
    const option = Array.from(document.querySelectorAll<HTMLElement>('[role="menuitem"]'))
      .find(item => item.textContent?.trim() === action);
    expect(option).toBeDefined();
    option!.click();
    await flushPromises();
    expect(document.body.textContent).toContain("示例工作流，暂不支持操作");
    expect(router.currentRoute.value.path).toBe("/workflows");
    expect(wrapper.findAll(".workflow-summary-card")).toHaveLength(MY_WORKFLOWS.length);
  }
  expect(list).not.toHaveBeenCalled();
  expect(remove).not.toHaveBeenCalled();
});
