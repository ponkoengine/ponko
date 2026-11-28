// The theme of a gallery page (web/gallery/README.md). Paper unless the
// button in the header has been pressed; choosing ink is remembered in this
// browser, and choosing paper again forgets it. Runs in the page's head, so
// the page is drawn in the right theme from the start.
{
  const root = document.documentElement;
  const KEY = "ponko-theme";
  try {
    if (localStorage.getItem(KEY) === "dark") root.dataset.theme = "dark";
  } catch {
    // No storage: paper.
  }
  document.addEventListener("click", (e) => {
    const button = e.target.closest?.("#theme");
    if (!button) return;
    const dark = root.dataset.theme !== "dark";
    if (dark) root.dataset.theme = "dark";
    else delete root.dataset.theme;
    button.setAttribute("aria-label", `Switch to the ${dark ? "light" : "dark"} theme`);
    try {
      if (dark) localStorage.setItem(KEY, "dark");
      else localStorage.removeItem(KEY);
    } catch {
      // No storage: the choice lasts for this page.
    }
  });
}
