// @vitest-environment happy-dom
// @vitest-environment-options {"settings":{"disableIframePageLoading":true}}
import { h } from "vue";
import { NMessageProvider } from "naive-ui";
import WorkflowCreateDialog from "../../components/workflows/WorkflowCreateDialog.vue";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { createMemoryHistory, createRouter, RouterView } from "vue-router";
import { afterEach, expect, it, vi } from "vitest";
import axe from "axe-core";
import { workflowNativeClient as native } from "../../api/workflow-native-client";
import WorkflowPage from "./WorkflowPage.vue";
import WorkflowEditorPage from "./WorkflowEditorPage.vue";
import { RECOMMENDED_WORKFLOWS } from "../../domain/workflow-showcase";
let wrapper: VueWrapper;
afterEach(() => { wrapper?.unmount(); vi.restoreAllMocks(); document.body.innerHTML = ""; });
async function setup(openForm = true) {
 const status = vi.spyOn(native, "status"); const list = vi.spyOn(native, "list");
 const open = vi.spyOn(native, "open"); const create = vi.spyOn(native, "create");
 const router=createRouter({history:createMemoryHistory(),routes:[
   {path:"/workflows",name:"workflows",component:WorkflowPage},
   {path:"/workflows/:workflowId",name:"workflow-editor",props:true,component:WorkflowEditorPage},
   {path:"/chat",component:{template:"<div>Chat</div>"}},
 ]});
 await router.push("/workflows"); wrapper=mount(NMessageProvider,{slots:{default:()=>h(RouterView)},attachTo:document.body,global:{plugins:[router]}});await flushPromises();
 if (openForm) await wrapper.get(".workflow-page__create-card").trigger("click");await flushPromises();
 return {router,create,open,status,list};
}
const button=(text:string)=>Array.from(document.querySelectorAll("button")).find(b=>b.textContent?.trim()===text)!;
async function fill(name="中文流程",description="本地文本整理") {
 const input=document.querySelector<HTMLInputElement>("#workflow-create-name")!; input.value=name;input.dispatchEvent(new Event("input",{bubbles:true}));
 const area=document.querySelector<HTMLTextAreaElement>("#workflow-create-description")!;area.value=description;area.dispatchEvent(new Event("input",{bubbles:true}));await flushPromises();
}
it("opens a labelled required form; ordinary corrections and cancellation never create",async()=>{
 const {create,router}=await setup();expect(create).not.toHaveBeenCalled();expect(button("进入临时画布").disabled).toBe(true);
 await fill("中".repeat(31),"描述");document.querySelector<HTMLInputElement>("#workflow-create-name")!.dispatchEvent(new Event("blur"));await flushPromises();
 expect(button("进入临时画布").disabled).toBe(true);expect(document.body.textContent).toContain("工作流名称不能超过 30 个字");
 await fill("中文流程","界".repeat(601));expect(button("进入临时画布").disabled).toBe(true);
 await fill();expect(button("进入临时画布").disabled).toBe(false);
 const a11y=await axe.run(document.querySelector('[role="dialog"]')!,{rules:{region:{enabled:false}}});expect(a11y.violations.filter(v=>v.impact==="critical"||v.impact==="serious")).toEqual([]);
 button("取消").click();await flushPromises();expect(create).not.toHaveBeenCalled();expect(router.currentRoute.value.path).toBe("/workflows");
});
it("keeps the user's next focus target when the creation dialog finishes closing", async () => {
  await setup();
  button("取消").click();
  await flushPromises();
  const trigger = wrapper.get<HTMLButtonElement>(".workflow-page__create-card");
  expect(trigger.attributes("data-restored-focus")).toBe("true");
  trigger.element.focus();
  const next = wrapper.get<HTMLButtonElement>(".workflow-page__filter");
  next.element.focus();
  await flushPromises();
  wrapper.getComponent(WorkflowCreateDialog).vm.$emit("closed");
  expect(document.activeElement).toBe(next.element);
});

it("enters a temporary editor without registering a workflow and cannot reopen it after leaving", async () => {
  const { router, status, list, create, open } = await setup();
  expect(document.querySelector('[role="dialog"]')?.textContent).toContain("离开画布后不会保存");
  await fill();
  button("进入临时画布").click();
  await flushPromises();
  expect(router.currentRoute.value.name).toBe("workflow-editor");
  expect(wrapper.get('iframe[title="工作流体验画布"]').attributes("src")).toMatch(/\/editor\/#showcase$/);
  const url = router.currentRoute.value.fullPath;
  expect(url).not.toContain("中文流程");
  await router.push("/workflows");
  await flushPromises();
  expect(wrapper.findAll(".workflow-summary-card")).toHaveLength(4);
  expect(wrapper.text()).not.toContain("中文流程");
  await router.push(url);
  await flushPromises();
  expect(wrapper.text()).toContain("本次画布体验已结束");
  expect(wrapper.find("iframe").exists()).toBe(false);
  for (const operation of [status, list, create, open]) expect(operation).not.toHaveBeenCalled();
});

it("using each recommendation shows an example notice without creating or navigating", async () => {
 const {create,router}=await setup(false);
 for (const recommended of RECOMMENDED_WORKFLOWS) {
  const use=wrapper.get(`button[aria-label="使用工作流：${recommended.title}"]`);
  await use.trigger("click");await flushPromises();
  expect(use.attributes("aria-expanded")).toBe("true");
  expect(document.body.textContent).toContain("此工作流为示例方案，暂未开放");
  expect(document.querySelector(".workflow-create-dialog")).toBeNull();
  expect(create).not.toHaveBeenCalled();
  expect(router.currentRoute.value.path).toBe("/workflows");
  await use.trigger("keyup", {key:"Escape"});await flushPromises();
 }
});

it("the ordinary creation form stays empty after dismissing a recommendation notice", async () => {
 const {create}=await setup(false);
 const use=wrapper.get(`button[aria-label="使用工作流：${RECOMMENDED_WORKFLOWS[1]!.title}"]`);
 await use.trigger("click");await flushPromises();
 await use.trigger("keyup", {key:"Escape"});await flushPromises();
 expect(create).not.toHaveBeenCalled();
 await wrapper.get(".workflow-page__create-card").trigger("click");await flushPromises();
 expect(document.querySelector<HTMLInputElement>("#workflow-create-name")!.value).toBe("");
 expect(document.querySelector<HTMLTextAreaElement>("#workflow-create-description")!.value).toBe("");
 expect(document.body.textContent).not.toContain("参考方案：");
});
