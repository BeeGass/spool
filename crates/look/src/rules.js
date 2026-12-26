// @ts-check
// Runs in every page that is checked, and says what is wrong with it.

// Every script that comes later can use it, and so can a call from outside.
var look = (() => {
  // What lies around a panel closes it, and is no key of its own.
  const KEYS = "button:not(.shade), a[href], input, select, [role=slider], [role=switch]";
  /** The crease of the half open phone, and so much of the screen on each side of it. */
  const CREASE = 12;

  /** @param {Element} part */
  const is_shown = (part) =>
    part.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) && !part.closest("[inert]");

  /** @param {Element} part */
  const name = (part) => {
    const label = part.getAttribute("aria-label");
    const labels = /** @type {HTMLInputElement} */ (part).labels;
    const text = /** @type {HTMLElement} */ (part).innerText;
    return (label || text || labels?.[0]?.innerText || part.getAttribute("title") || "").trim();
  };

  /** @param {Element} part */
  const said = (part) => {
    const kind = part.className && typeof part.className === "string" ? `.${part.className.trim().replace(/\s+/g, ".")}` : "";
    return `${part.tagName.toLowerCase()}${kind} "${name(part).replace(/\s+/g, " ").slice(0, 40)}"`;
  };

  /** The part of the page that counts now: a panel, if one is open. */
  const stage = () => document.querySelector("dialog[open]") ?? document.body;

  const texts = () => {
    const found = [];
    const walker = document.createTreeWalker(stage(), NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const part = node.parentElement;
      if (!part || !node.textContent?.trim() || part.closest(".read-only-aloud, .icons, noscript, script")) continue;
      if (!is_shown(part)) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      const boxes = [...range.getClientRects()].filter((box) => box.width > 0 && box.height > 0);
      if (boxes.length > 0) found.push({ part, text: node.textContent.trim(), boxes });
    }
    return found;
  };

  /** @param {string} colour */
  const parse = (colour) => {
    const numbers = colour.match(/[\d.]+/g)?.map(Number) ?? [0, 0, 0, 0];
    const [red, green, blue, alpha = 1] = numbers;
    return colour.startsWith("color(") ? [red * 255, green * 255, blue * 255, alpha] : [red, green, blue, alpha];
  };

  /** @param {number[]} over @param {number[]} under */
  const blend = (over, under) => {
    const alpha = over[3];
    return [0, 1, 2].map((n) => over[n] * alpha + under[n] * (1 - alpha)).concat(1);
  };

  /** @param {number[]} colour */
  const bright = (colour) => {
    const [red, green, blue] = colour.slice(0, 3).map((part) => {
      const share = part / 255;
      return share <= 0.04045 ? share / 12.92 : ((share + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
  };

  /** @param {number[]} one @param {number[]} two */
  const contrast = (one, two) => {
    const [high, low] = [bright(one), bright(two)].sort((a, b) => b - a);
    return (high + 0.05) / (low + 0.05);
  };

  /** What lies behind a text. Over a picture it can be anything, so the worst of both ends counts. */
  const behind = (/** @type {Element} */ part) => {
    /** @type {number[][]} */
    const layers = [];
    let ends = [[0, 0, 0, 1]];
    for (let at = /** @type {Element | null} */ (part); at; at = at.parentElement) {
      const colour = parse(getComputedStyle(at).backgroundColor);
      if (colour[3] > 0) layers.push(colour);
      if (colour[3] === 1) break;
      if (at.matches(".lens, .player")) {
        ends = [[0, 0, 0, 1], [255, 255, 255, 1]];
        break;
      }
    }
    return ends.map((end) => layers.reduceRight((under, over) => blend(over, under), end));
  };

  /** The boxes of a text that can be seen without scrolling. */
  const in_view = (/** @type {{ part: Element, boxes: DOMRect[] }} */ { part, boxes }) => {
    const pane = part.closest(".pane, .story")?.getBoundingClientRect();
    const bar = document.querySelector("nav.tabs")?.getBoundingClientRect();
    const covered = (/** @type {DOMRect} */ box) =>
      Boolean(bar && bar.height > 0 && bar.top > 0 && !part.closest("nav.tabs") && box.bottom > bar.top);
    return boxes.filter((box) => !covered(box) && (!pane || (box.top >= pane.top && box.bottom <= pane.bottom)));
  };

  /** A notice is mostly about the key that was pressed last, so it must not lie on one. The printer's own
   * message only grows when it is tapped. */
  const under_notice = () => {
    const notice = document.querySelector(".toast .notice:not([data-away])")?.getBoundingClientRect();
    if (!notice || document.querySelector("dialog[open]")) return [];
    const covers = (/** @type {DOMRect} */ box) =>
      box.left < notice.right && box.right > notice.left && box.top < notice.bottom && box.bottom > notice.top;
    return [...document.querySelectorAll(".pane :is(button:not(.message), input, select)")]
      .filter((key) => is_shown(key) && covers(key.getBoundingClientRect()))
      .map((key) => `the notice lies on ${said(key)}`);
  };

  /** So many pixels of a page may lie below the screen. Nobody misses them. */
  const SPARE = 2;

  /** With larger letters a page may scroll, and a notice finds no place without keys. */
  const check = (/** @type {boolean} */ fits, /** @type {boolean} */ usual) => {
    /** @type {string[]} */
    const wrong = [];
    const all = texts();
    const table = document.documentElement.dataset.fold === "table";
    const crossing = (/** @type {DOMRect} */ box) =>
      table && box.top < innerHeight / 2 + CREASE && box.bottom > innerHeight / 2 - CREASE;

    if (document.documentElement.scrollWidth > innerWidth) wrong.push("the page is wider than the screen");
    if (usual) wrong.push(...under_notice());
    if (fits) {
      for (const pane of document.querySelectorAll(".pane, .story")) {
        const more = pane.scrollHeight - pane.clientHeight;
        const scrolls = getComputedStyle(pane).overflowY === "auto";
        if (scrolls && is_shown(pane) && more > SPARE) wrong.push(`${said(pane).split(" ")[0]} is ${more} pixels longer than the screen`);
      }
    }
    for (const { part, text, boxes } of all) {
      const short = JSON.stringify(text.slice(0, 50));
      if (boxes.some((box) => box.left < -0.5 || box.right > innerWidth + 0.5)) {
        wrong.push(`${short} runs over the edge of the screen`);
      }
      if (boxes.some(crossing)) wrong.push(`${short} lies on the crease`);
      for (let at = /** @type {Element | null} */ (part); at && at !== document.body; at = at.parentElement) {
        const style = getComputedStyle(at);
        if (style.display === "contents") continue;
        // A tap shows all of it.
        if (style.webkitLineClamp !== "none" && at.closest("[aria-expanded=false]")) break;
        const box = at.getBoundingClientRect();
        // Where three dots stand for the rest, a hair too much already costs the last letters.
        const spare = style.textOverflow === "ellipsis" ? 0.02 : 1;
        if (style.overflowX !== "visible" && boxes.some((one) => one.right > box.right + spare || one.left < box.left - spare)) {
          wrong.push(`${short} is cut off by ${said(at)}`);
          break;
        }
        const scrolls = style.overflowY === "auto" || style.overflowY === "scroll";
        if (scrolls) break;
        if (style.overflowY !== "visible" && boxes.some((one) => one.bottom > box.bottom + 2 || one.top < box.top - 2)) {
          wrong.push(`${short} is cut off below or above by ${said(at)}`);
          break;
        }
      }
      const style = getComputedStyle(part);
      const [under] = behind(part).sort((a, b) => contrast(parse(style.color), a) - contrast(parse(style.color), b));
      const ratio = contrast(blend(parse(style.color), under), under);
      if (ratio < 4.5) wrong.push(`${short} is hard to read: ${ratio.toFixed(1)} to 1`);
    }

    // Neighbours that run into each other.
    const seen = all.map(in_view);
    for (let one = 0; one < all.length; one += 1) {
      for (let two = one + 1; two < all.length; two += 1) {
        if (all[one].part === all[two].part) continue;
        // A notice lies on top of the page for a moment.
        if (Boolean(all[one].part.closest(".toast")) !== Boolean(all[two].part.closest(".toast"))) continue;
        const touch = seen[one].some((a) =>
          seen[two].some((b) => {
            // The box of a line has room above and below the letters.
            const [top, bottom] = [a, b].map((box) => [box.top + box.height * 0.22, box.bottom - box.height * 0.22])
              .reduce(([top, bottom], [high, low]) => [Math.max(top, high), Math.min(bottom, low)]);
            return Math.min(a.right, b.right) - Math.max(a.left, b.left) > 2 && bottom - top > 1;
          }),
        );
        if (touch) {
          wrong.push(`${JSON.stringify(all[one].text.slice(0, 40))} runs into ${JSON.stringify(all[two].text.slice(0, 40))}`);
        }
      }
    }

    for (const key of stage().querySelectorAll(KEYS)) {
      if (!is_shown(key)) continue;
      const box = key.getBoundingClientRect();
      if (box.width === 0 || box.bottom < 0 || box.top > innerHeight) continue;
      if (!name(key)) wrong.push(`${said(key)} has no name`);
      if (crossing(box)) wrong.push(`${said(key)} lies on the crease`);
      // Something around it takes the finger, and finds out what was meant.
      if (getComputedStyle(key).pointerEvents === "none") continue;
      const [x, y] = [(box.left + box.right) / 2, (box.top + box.bottom) / 2];
      const ends = [[Math.min(box.width / 2 - 1, 21), 0], [0, Math.min(box.height / 2 - 1, 21)]];
      if (box.width < 43.5) ends[0][0] = 21;
      if (box.height < 43.5) ends[1][1] = 21;
      for (const [dx, dy] of ends) {
        for (const side of [-1, 1]) {
          const [px, py] = [x + dx * side, y + dy * side];
          if (px < 0 || py < 0 || px >= innerWidth || py >= innerHeight) continue;
          const hit = document.elementFromPoint(px, py);
          const label = /** @type {HTMLInputElement} */ (key).labels?.[0];
          if (hit && !hit.closest(".toast") && !key.contains(hit) && !label?.contains(hit) && !is_covered(key)) {
            wrong.push(`${said(key)} is too small to touch: ${Math.round(box.width)} × ${Math.round(box.height)}, ${said(hit)} is in the way`);
          }
        }
      }
    }
    return [...new Set(wrong)];
  };

  /** Whether something fixed, like the bar with the tabs, lies over it while the page is scrolled there. */
  const is_covered = (/** @type {Element} */ key) => {
    const box = key.getBoundingClientRect();
    const bar = document.querySelector("nav.tabs")?.getBoundingClientRect();
    const pane = key.closest(".pane")?.getBoundingClientRect();
    if (bar && bar.width > 0 && !key.closest("nav.tabs") && box.bottom > bar.top - 22 && box.top < bar.bottom && box.right > bar.left) return true;
    return Boolean(pane && (box.bottom > pane.bottom - 22 || box.top < pane.top + 22));
  };

  /** @param {string} wanted */
  const find = (wanted) => {
    const keys = [...stage().querySelectorAll(KEYS)].filter(is_shown);
    return keys.find((key) => name(key) === wanted) ?? keys.find((key) => name(key).startsWith(wanted));
  };

  const wait = (/** @type {number} */ time) => new Promise((done) => setTimeout(done, time));
  const frame = () => new Promise((done) => requestAnimationFrame(done));

  /** So many milliseconds may pass until a picture is there. After that there is none. */
  const PATIENCE = 9000;

  const is_ready = () => {
    const app = document.querySelector(".app");
    if (!app || document.fonts.status !== "loaded" || app.querySelector("[data-face=opening]")) return false;
    const lenses = [...document.querySelectorAll(".lens")].filter(is_shown);
    const live = lenses.every((lens) => lens.matches("[data-old]") || lens.querySelector("[data-live]"));
    // One far below is fetched only when somebody scrolls there.
    const images = [...document.images].filter((image) => is_shown(image) && image.getBoundingClientRect().top < innerHeight);
    return (live || performance.now() > PATIENCE) && images.every((image) => image.complete);
  };

  /** What is still on its way to its place. */
  const moving = () =>
    document.getAnimations().filter((one) => one.playState === "running" && one.effect?.getComputedTiming().endTime !== Infinity);

  /** Waits until the page has drawn itself for a new screen or look, and nothing moves any more. */
  const settle = async () => {
    // The page learns of a new screen only when it is drawn.
    for (let n = 0; n < 4; n += 1) await frame();
    for (let n = 0; n < 60 && (moving().length > 0 || !is_ready()); n += 1) {
      await wait(50);
      await frame();
    }
    await frame();
  };

  /** Opens a sliced file by its name, because nobody knows its number. */
  const open = async (/** @type {string} */ wanted) => {
    for (let tries = 0; tries < 200; tries += 1) {
      const rows = [...document.querySelectorAll("a.file")].filter(is_shown);
      const row = rows.find((row) => /** @type {HTMLElement} */ (row.querySelector(".name"))?.innerText === wanted);
      if (row) {
        /** @type {HTMLElement} */ (row).click();
        break;
      }
      await wait(25);
    }
    await settle();
  };

  return { check, find, is_ready, moving, open, settle, texts };
})();
