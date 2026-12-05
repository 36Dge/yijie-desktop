import { isAccountShowcase } from "./personal-profile";
import { isDemoFastLocalProfile } from "./local-profile";

export function isWorkflowShowcaseUiEnabled(
  environment: unknown,
  profile: unknown,
  login?: unknown,
): boolean {
  return isDemoFastLocalProfile(environment, profile) || isAccountShowcase(environment, profile, login);
}

export const workflowShowcaseUiEnabled = isWorkflowShowcaseUiEnabled(
  import.meta.env.VITE_YIJIE_ENV,
  import.meta.env.VITE_YIJIE_LOCAL_PROFILE,
  import.meta.env.VITE_YIJIE_LOGIN_PROFILE,
);
