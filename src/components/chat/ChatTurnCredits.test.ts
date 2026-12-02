// @vitest-environment happy-dom
import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, expect, it, vi } from "vitest";

const { invoke, chat } = vi.hoisted(() => ({
  invoke: vi.fn(),
  chat: {context: {contextId: "foreground"}, selectedSessionId: "chat", hasAction: () => true},
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../../stores/chat.store", () => ({ useChatStore: () => chat }));

afterEach(() => {
  vi.clearAllTimers();
  vi.useRealTimers();
  vi.unstubAllEnvs();
  vi.resetModules();
  invoke.mockReset();
});

it.each(["phone_sms", "demo_fast"])("shows the scoped pending and settled charge with %s", async identity => {
  vi.stubEnv("VITE_YIJIE_ENV", "local");
  vi.stubEnv("VITE_YIJIE_LOGIN_PROFILE", identity === "phone_sms" ? identity : "");
  vi.stubEnv("VITE_YIJIE_LOCAL_PROFILE", identity === "demo_fast" ? identity : "");
  const { dailyProductEnabled } = await import("../../authorization/local-profile");
  expect(dailyProductEnabled).toBe(true);
  let settled = false;
  invoke.mockImplementation(async (command, args) => {
    const data = {balance_hundredths: 3000, revision: settled ? 2 : 1, state: settled ? "settled" : "pending",
      points_hundredths: settled ? 80 : null};
    if (identity === "phone_sms") {
      expect(command).toBe("personal_read_balance");
      expect(args).toEqual({contextId: "foreground", sessionId: "chat", turnId: "turn"});
      return data;
    }
    expect(command).toBe("chat_read_credits_v1");
    expect(args.request.payload).toEqual({sessionId: "chat", turnId: "turn"});
    return {schemaVersion: 1, requestId: args.request.requestId, data};
  });
  const {default: Footer} = await import("./ChatTurnCredits.vue");
  vi.useFakeTimers();
  const wrapper = mount(Footer, {props: {turnId: "turn"}});
  try {
    await flushPromises();
    expect(wrapper.text()).toBe("积分待结算");
    settled = true;
    await vi.advanceTimersByTimeAsync(1500);
    await flushPromises();
    expect(wrapper.get("[aria-label]").attributes("aria-label")).toBe("本轮共消耗 0.80 积分");
    expect(invoke).toHaveBeenCalledTimes(2);
  } finally { wrapper.unmount(); }
});

it.each(["phone_sms", "demo_fast"])("shows one fallback footer for interrupted and structured %s turns", async identity => {
  vi.stubEnv("VITE_YIJIE_ENV", "local");
  vi.stubEnv("VITE_YIJIE_LOGIN_PROFILE", identity === "phone_sms" ? identity : "");
  vi.stubEnv("VITE_YIJIE_LOCAL_PROFILE", identity === "demo_fast" ? identity : "");
  const {default: Group} = await import("./ChatTurnGroup.vue");
  const {traceTurn, traceItem} = await import("../../domain/conversation-activity-fixtures");
  const interrupted = {...traceTurn([]), domainStatus: "interrupted" as const};
  const draft = traceTurn([traceItem("draft", "agentMessage", {phase: "final_answer", text: "计划草稿"})]);
  for (const turn of [interrupted, draft]) {
    const wrapper = mount(Group, {
      props: {turn, position: 1}, slots: turn === draft ? {"structured-answer": "审阅草案"} : {},
      global: {stubs: {ChatTurnCredits: true}},
    });
    try {
      const footers = wrapper.findAll("chat-turn-credits-stub");
      expect(footers).toHaveLength(1);
      expect(footers[0]?.attributes("turnid")).toBe(turn.turnId);
    } finally { wrapper.unmount(); }
  }

});
