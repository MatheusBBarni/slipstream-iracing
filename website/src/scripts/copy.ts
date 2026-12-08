// Copy buttons next to terminal commands.
for (const button of document.querySelectorAll<HTMLButtonElement>("[data-copy]")) {
  const label = button.getAttribute("aria-label") ?? "Copy";
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copy ?? "");
    } catch {
      return;
    }
    button.classList.add("copied");
    button.setAttribute("aria-label", "Copied");
    window.setTimeout(() => {
      button.classList.remove("copied");
      button.setAttribute("aria-label", label);
    }, 1600);
  });
}
