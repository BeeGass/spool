// @ts-check
// Runs in the page whose speed is measured, before anything of its own.

var speed = (() => {
  /** Milliseconds of each piece of work that has blocked the page, and when it began. @type {[number, number][]} */
  const work = [];

  /** When the page was there. What came before is the start itself, which has a number of its own. */
  let there = Infinity;

  /** What has changed its place by itself. @type {string[]} */
  const moved = [];

  /** @param {string} type @param {(entry: any) => void} take */
  const watch = (type, take) =>
    new PerformanceObserver((list) => list.getEntries().forEach(take)).observe({ type, buffered: true });

  watch("longtask", ({ startTime, duration }) => work.push([startTime, duration]));

  /**
   * Words at the end of a line, or in the middle of a key, begin somewhere else when they change. Then one
   * side or the middle stays where it was.
   * @param {DOMRectReadOnly} from @param {DOMRectReadOnly} to
   */
  const has_only_grown = (from, to) =>
    from.top === to.top &&
    [from.left - to.left, from.right - to.right, from.left + from.right - to.left - to.right].some((way) => Math.abs(way) < 2);

  watch("layout-shift", ({ startTime, sources }) => {
    for (const { node, previousRect, currentRect } of sources) {
      const part = node instanceof Element ? node : node?.parentElement;
      // Nobody sees where a notice waits until it is needed.
      if (part?.closest(".toast")?.querySelector("[data-away]")) continue;
      // The sign on a key makes room for its words. A key that moves itself is told of as a key.
      const key = part?.closest("button, a");
      if ((key && key !== part) || has_only_grown(previousRect, currentRect)) continue;
      const [from, to] = [previousRect, currentRect].map(({ left, top, width, height }) =>
        [left, top, width, height].map(Math.round).join(" "),
      );
      const words = part?.textContent?.trim().replace(/\s+/g, " ").slice(0, 30);
      moved.push(`"${words}" (${part?.className}) after ${Math.round(startTime)} ms: ${from} -> ${to}`);
    }
  });

  /**
   * The first frame in which something is so: how many it took from now on, and when it was drawn, on the
   * clock of the page and on that of the computer.
   * @param {() => unknown} is_so
   * @returns {Promise<{ frames: number, at: number, clock: number }>}
   */
  const first = (is_so) =>
    new Promise((done) => {
      let frames = 0;
      const look = () => {
        frames += 1;
        if (!is_so()) {
          requestAnimationFrame(look);
          return;
        }
        // The next task runs when this frame is finished.
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = () => {
          const at = performance.now();
          done({ frames, at, clock: performance.timeOrigin + at });
        };
        port2.postMessage(null);
      };
      requestAnimationFrame(look);
    });

  /**
   * The same, from the next touch on.
   * @param {"pointerdown" | "pointerup"} kind
   * @param {() => unknown} is_so
   * @returns {Promise<{ frames: number, time: number }>}
   */
  const after = (kind, is_so) =>
    new Promise((done) => {
      const begin = async (/** @type {Event} */ { timeStamp }) => {
        const { frames, at } = await first(is_so);
        done({ frames, time: at - timeStamp });
      };
      addEventListener(kind, begin, { capture: true, once: true });
    });

  const state = () => document.querySelector(".tab.print .state")?.textContent?.trim();

  /** A key, a tab or a file. @param {string} name */
  const key = (name) => {
    const keys = [...document.querySelectorAll(".tab[data-on] :is(button, a), .tabs a")];
    /** @param {Element} part */
    const is = (part) => (part.querySelector(".name") ?? part).textContent?.trim() === name;
    const found = keys.find((part) => part.checkVisibility() && is(part));
    if (!found) throw new Error(`no key is called ${name}`);
    return found;
  };

  const any = first(() => document.querySelector(".tab[data-on] .pane"));
  any.then(({ at }) => (there = at));

  return {
    work: () => work.filter(([begin]) => begin >= there),
    moved,
    first,
    state,

    /** What the start brings. The print is paused while the app is closed. */
    start: {
      any,
      known: first(() => state() === "Printing"),
      present: first(() => state() === "Paused"),
      live: first(() => document.querySelector(".tab.print .said[data-live]")),
    },

    /** The next start comes from the phone itself. */
    is_installed: async () => {
      await navigator.serviceWorker.ready;
      return true;
    },

    /** The middle of a key. @param {string} name */
    place: (name) => {
      const { left, top, width, height } = key(name).getBoundingClientRect();
      return [left + width / 2, top + height / 2];
    },

    /** @param {string} name */
    sinks: (name) => {
      const part = key(name);
      return after("pointerdown", () => part.matches("[data-down]"));
    },

    /** @param {string} name @param {string} words */
    becomes: (name, words) => {
      const part = key(name);
      return after("pointerup", () => part.textContent?.trim() === words);
    },

    /** @param {string} tab */
    opens: (tab) =>
      after("pointerup", () => document.querySelector(".tab[data-on]")?.getAttribute("aria-label") === tab),

    /** @param {string} file */
    shows: (file) =>
      after("pointerup", () => {
        const page = document.querySelector(".tab[data-on] .pane.detail");
        const is_there = page?.checkVisibility({ checkVisibilityCSS: true });
        return is_there && page?.querySelector(".t1")?.textContent?.trim() === file;
      }),

    /**
     * The first picture of the camera that is much darker than the one before it, and when it was seen.
     * @returns {Promise<number>}
     */
    darkens: () =>
      new Promise((done) => {
        const video = /** @type {HTMLVideoElement} */ (document.querySelector("video"));
        const small = new OffscreenCanvas(16, 9);
        const pen = small.getContext("2d", { willReadFrequently: true });
        let before = 0;
        /** @param {number} _now @param {VideoFrameCallbackMetadata} about */
        const look = (_now, about) => {
          pen?.drawImage(video, 0, 0, small.width, small.height);
          const points = pen?.getImageData(0, 0, small.width, small.height).data ?? [];
          let bright = 0;
          for (let at = 0; at < points.length; at += 4) bright += points[at] + points[at + 1] + points[at + 2];
          before = Math.max(before, bright);
          if (bright < before * 0.8) done(performance.timeOrigin + about.expectedDisplayTime);
          else video.requestVideoFrameCallback(look);
        };
        video.requestVideoFrameCallback(look);
      }),
  };
})();
