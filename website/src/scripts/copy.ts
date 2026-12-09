// Copy buttons next to terminal commands. The result is shown on the button
// and announced through a polite live region, since screen readers don't read
// out a changed aria-label.
import { clientStrings } from "../i18n/client";

const buttons = document.querySelectorAll<HTMLButtonElement>("[data-copy]");

if (buttons.length > 0) {
  const status = document.createElement("p");
  status.className = "visually-hidden";
  status.setAttribute("role", "status");
  document.body.append(status);

  for (const button of buttons) {
    let reset: number | undefined;
    button.addEventListener("click", async () => {
      let message: string;
      try {
        await navigator.clipboard.writeText(button.dataset.copy ?? "");
        button.dataset.copiedLabel = clientStrings().copiedShort;
        button.classList.add("copied");
        message = clientStrings().copied;
      } catch {
        message = clientStrings().copyFailed;
      }
      status.textContent = message;
      window.clearTimeout(reset);
      reset = window.setTimeout(() => {
        button.classList.remove("copied");
        status.textContent = "";
      }, 1600);
    });
  }
}
