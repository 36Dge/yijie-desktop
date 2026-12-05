import { describe, expect, it } from "vitest";
import { isStoreShowcaseUiEnabled } from "./store-showcase-ui-config";

describe("Store showcase UI profile", () => {
  it("opens only for the exact local demo_fast profile", () => {
    expect(isStoreShowcaseUiEnabled("local", "demo_fast")).toBe(true);

    for (const [environment, profile] of [
      ["production", "demo_fast"],
      ["local", "production_hardened"],
      ["local", "DEMO_FAST"],
      [undefined, "demo_fast"],
      ["local", undefined],
    ]) {
      expect(isStoreShowcaseUiEnabled(environment, profile)).toBe(false);
    }
  });
  it("enables the example page for authenticated public account profiles", () => {
    for (const env of ["local", "staging", "production"]) {
      expect(isStoreShowcaseUiEnabled(env, undefined, "phone_sms")).toBe(true);
    }
    expect(isStoreShowcaseUiEnabled("production", "demo_fast", "phone_sms")).toBe(false);
  });
});
