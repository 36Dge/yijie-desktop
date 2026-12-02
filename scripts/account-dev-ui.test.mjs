import assert from "node:assert/strict";
import test from "node:test";
import { needsAccountReload } from "./account-dev-ui.mjs";

const account = "/src/pages/access/PersonalLoginApp.vue";
function update(path, acceptedPath = path, isWithinCircularImport = false) {
  return { type: "update", updates: [{ type: "js-update", path, acceptedPath, isWithinCircularImport }] };
}

test("passes Vue, stylesheet and accepted TypeScript changes through Vite", () => {
  for (const message of [
    update("/src/pages/access/PersonalLoginGuide.vue"),
    update(account + "?vue&type=style&index=0&lang.css"),
    update("/src/components/yijie/YjAboutDialog.vue", "/src/data/desktop-release.ts"),
    { type: "update", updates: [{ type: "css-update", path: "/src/styles/main.css" }] },
  ]) assert.equal(needsAccountReload(message), false);
});

test("lets the account owner decide before a page or login controller reload", () => {
  for (const message of [
    { type: "full-reload", path: "*" },
    update(account), update("/src/main.ts", account),
    update("/src/App.vue", "/src/lib.ts", true),
  ]) assert.equal(needsAccountReload(message), true);
});
