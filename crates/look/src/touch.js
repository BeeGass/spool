// @ts-check
// Runs in the page that is used with fingers, after rules.js, and says where things are.

var touch = (() => {
  /** @param {string} wanted @returns {HTMLElement} */
  const only = (wanted) => /** @type {HTMLElement} */ (document.querySelector(wanted));
  const dialog = () => /** @type {HTMLDialogElement} */ (only("dialog"));
  const panel = () => only("dialog .panel");
  const notice = () => only(".toast .notice");

  /** How a part is moved and made larger now, also in the middle of a movement. @param {Element} part */
  const matrix = (part) => new DOMMatrix(getComputedStyle(part).transform);

  /**
   * Where a finger can touch it. On a panel that still comes up it may be nowhere yet.
   * @param {Element | undefined} part @returns {[number, number] | null}
   */
  const middle = (part) => {
    if (!part) return null;
    if (!part.closest("dialog")) part.scrollIntoView({ block: "nearest" });
    const { left, top, width, height } = part.getBoundingClientRect();
    const [x, y] = [left + width / 2, top + height / 2];
    return y > 0 && y < innerHeight - 4 ? [x, y] : null;
  };

  /** The one of the open tab that can be seen. @param {string} wanted */
  const seen = (wanted) =>
    /** @type {HTMLElement | undefined} */ ([...document.querySelectorAll(`.tab[data-on] ${wanted}`)].find((part) => part.checkVisibility()));

  return {
    is_open: () => dialog().open,

    /** So many pixels the panel lies below its place. */
    panel: () => (dialog().open ? matrix(panel()).m42 : Infinity),

    /** Where a finger takes hold of it. */
    grip: () => {
      const { left, top, width } = panel().getBoundingClientRect();
      return [left + width / 2, top + 24];
    },

    /** How dark the page behind it is, from 0 to 1. */
    shade: () => Number(getComputedStyle(only(".shade")).opacity),

    /** What the short notice says. Empty when nobody can see it. */
    notice: () => {
      const { opacity, visibility } = getComputedStyle(notice());
      return Number(opacity) > 0.02 && visibility === "visible" ? notice().innerText.replace(/\s+/g, " ") : "";
    },

    /** So many pixels it lies below its place. */
    pushed: () => matrix(notice()).m42,

    on_notice: () => middle(notice()),

    /** The middle of a key. @param {string} name */
    on: (name) => middle(look.find(name)),

    /** The place at this part of the width of a scale. @param {string} name @param {number} part */
    along: (name, part) => {
      const scale = seen(`.scale[aria-label="${name}"]`);
      const at = middle(scale);
      return scale && at && [at[0] + scale.offsetWidth * (part - 0.5), at[1]];
    },

    /** The number that a setting shows. @param {string} name */
    value: (name) => parseInt(seen(`.stepper[aria-label="${name}"] output`)?.innerText ?? "", 10) || 0,

    /** Whether this can be read on the page. @param {string} words */
    says: (words) => look.texts().some(({ text }) => text === words),

    /** How large the picture of the camera is shown, and where its corner lies. */
    picture: () => {
      const { m11, m41, m42 } = matrix(only(".tab.print .lens .frame"));
      return [m11, m41, m42];
    },

    on_picture: () => middle(only(".tab.print .lens")),

    /** The name of the tab that is open. */
    tab: () => only(".tab[data-on]").getAttribute("aria-label"),

    /** What the printer does, as the page Print says it. Nothing while it has to be connected first. */
    state: () => only(".tab.print .state")?.textContent?.trim(),

    /** The name of the file whose page is open. */
    file: () => seen(".pane.detail .start") && seen(".pane.detail .bar h1")?.innerText,

    /** The picture on that page. */
    on_tile: () => middle(seen(".pane.detail .start .tile")),

    /** Whether it lies in its place, like one that has never flown. */
    lies: () => {
      const tile = seen(".pane.detail .start .tile");
      return Boolean(tile && matrix(tile).isIdentity && tile.getAnimations().length === 0);
    },

    /** A tap anywhere on the video lets it play or wait. */
    on_film: () => middle(seen(".player")),

    /** The video in the player: its name, the second it shows, how long it is, and whether it plays. */
    film: () => {
      const video = /** @type {HTMLVideoElement | undefined} */ (seen(".player video"));
      if (!video) return {};
      const { top, bottom } = video.getBoundingClientRect();
      return {
        name: seen(".player + .stack .t2")?.innerText,
        at: video.currentTime,
        long: video.duration,
        runs: !video.paused,
        is_seen: top >= 0 && bottom <= innerHeight,
      };
    },

    /**
     * Hands a file to the app from outside, as another app does.
     * @param {string} address @param {string} name @param {string} content in base64
     */
    share: (address, name, content) => {
      const bytes = Uint8Array.from(atob(content), (letter) => letter.charCodeAt(0));
      const files = new DataTransfer();
      files.items.add(new File([bytes], name));
      const form = Object.assign(document.createElement("form"), {
        method: "post",
        enctype: "multipart/form-data",
        action: address,
      });
      const file = Object.assign(document.createElement("input"), { type: "file", name: "file", files: files.files });
      form.append(file);
      document.body.append(form);
      form.submit();
    },
  };
})();
