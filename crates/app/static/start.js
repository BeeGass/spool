import start from "/a/app.js";

await start({ module_or_path: "/a/app.wasm" });
// Last, so that storing the pages for the next time does not hold up the first time.
navigator.serviceWorker?.register("/sw.js");
