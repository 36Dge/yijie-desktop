export const personalLogoutEvent = "yijie-personal-logout";

export function requestPersonalLogout() {
  window.dispatchEvent(new Event(personalLogoutEvent));
}
