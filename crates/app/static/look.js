// Runs before anything is drawn, so that the page does not change its colours while it opens.
document.documentElement.dataset.look = localStorage.getItem("look") ?? "dark";
