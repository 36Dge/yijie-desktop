import type { InputProps } from "naive-ui";

export const inputFocusBorder = {
  borderFocus: "var(--yj-border-width) solid var(--yj-color-border-strong)",
} satisfies NonNullable<InputProps["themeOverrides"]>;

export const searchInputBorders = {
  border: "var(--yj-border-width) solid var(--yj-color-border-subtle)",
  ...inputFocusBorder,
} satisfies NonNullable<InputProps["themeOverrides"]>;
