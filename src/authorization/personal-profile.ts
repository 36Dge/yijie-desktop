export const personalLoginEnabled =
  import.meta.env.VITE_YIJIE_ENV === "local" &&
  import.meta.env.VITE_YIJIE_LOGIN_PROFILE === "phone_sms" &&
  !import.meta.env.VITE_YIJIE_LOCAL_PROFILE;

export const personalPageReloadEvent = "yijie:account-page-reload";

export function isAccountShowcase(environment: unknown, profile: unknown, login: unknown): boolean {
  return login === "phone_sms" && !profile
    && (environment === "local" || environment === "staging" || environment === "production");
}
