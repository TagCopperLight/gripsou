import "@testing-library/jest-dom";
import { createElement } from "react";
import { act, render } from "@testing-library/react";
import { afterEach, beforeEach } from "vitest";
import { ErrorToasts } from "../src/shell/ErrorToasts";
import { clearErrors } from "../src/lib/errorToasts";
import { i18nReady } from "../src/i18n";

await i18nReady;

if (!Element.prototype.scrollTo) {
  Element.prototype.scrollTo = function scrollTo() {};
}
window.scrollTo = function scrollTo() {};

window.matchMedia = (query: string) =>
  ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList;

beforeEach(() => {
  render(createElement(ErrorToasts));
});
afterEach(() => {
  act(() => clearErrors());
});
