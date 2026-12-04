import { personalLoginEnabled } from "./personal-profile";

type WorkspaceBinding = Readonly<{ prefix: string; label: string; userId: string; tenantId: string }>;
let active: WorkspaceBinding | null = null;

export function bindPersonalWorkspace(user: string, tenant: string, nickname?: string | null) {
  const run = import.meta.env.DEV && import.meta.env.VITE_YIJIE_FIRST_FULL_ACCESS_RUN;
  const storageRoot = run ? `yijie.first-full-access.${run}` : "yijie.account";
  const prefix = `${storageRoot}.${user}.${tenant}.`;
  if (active && active.prefix !== prefix) throw new Error("personal_workspace_changed");
  active ??= { prefix, label: nickname ?? "用户", userId: user, tenantId: tenant };
}

export function clearPersonalWorkspace() { active = null; }
export function personalAccountLabel() { return active?.label ?? ""; }
export function workspaceMemoryScope() { return personalLoginEnabled ? active : undefined; }

export function workspaceStorage(storage: Storage): Storage {
  if (!personalLoginEnabled) return storage;
  const binding = active;
  if (!binding) throw new Error("personal_workspace_locked");

  function prefix(): string {
    if (!binding || active !== binding) throw new Error("personal_workspace_locked");
    return binding.prefix;
  }
  function keys(): string[] {
    const current = prefix();
    return Array.from({ length: storage.length }, (_, i) => storage.key(i))
      .filter((key): key is string => key !== null && key.startsWith(current))
      .map(key => key.slice(current.length));
  }
  return {
    get length() { return keys().length; },
    key(index: number) { return keys()[index] ?? null; },
    clear() { for (const key of keys()) storage.removeItem(prefix() + key); },
    getItem(key: string) { return storage.getItem(prefix() + key); },
    setItem(key: string, value: string) { storage.setItem(prefix() + key, value); },
    removeItem(key: string) { storage.removeItem(prefix() + key); },
  };
}
