import type { GlobalThemeOverrides } from "naive-ui";
import { searchInputBorders } from "./field-borders";

const { border, borderFocus } = searchInputBorders;
const borderHover = "var(--yj-border-width) solid var(--yj-color-border-default)";

export const scheduleFieldTheme: GlobalThemeOverrides = {
  Input: { border, borderDisabled: border, borderHover, borderFocus },
  InternalSelection: { border, borderHover, borderFocus, borderActive: borderFocus },
  Checkbox: { border, borderDisabled: border, borderFocus },
};
