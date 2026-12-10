import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

// Touch screens (a phone using Access from anywhere): screens put the cursor in their first
// field when they open, which is right for the keyboard-first desktop but pops up the phone's
// keyboard on every screen. There, a field only gets the cursor from code when another field
// already has it (e.g. moving to the next field after Enter); otherwise the seller taps it.
if (matchMedia("(hover: none) and (pointer: coarse)").matches) {
  const focus = HTMLElement.prototype.focus;
  const typing = (el: Element | null) => !!el && el.matches("input:not([type=checkbox]):not([type=radio]), textarea, select, [contenteditable]");
  HTMLElement.prototype.focus = function (this: HTMLElement, opts?: FocusOptions) {
    if (typing(this) && !typing(document.activeElement)) return;
    focus.call(this, opts);
  };
}

mount(App, { target: document.getElementById("app")! });
