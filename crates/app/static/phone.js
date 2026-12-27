// @ts-check
// What only the browser can do and what has no typed way in from Rust yet: the live picture, the screen
// that stays on or turns, and which network the phone uses.

/** Seconds that the picture may be behind before it plays a little faster, and before it jumps. */
const [LATE, FAR] = [0.9, 3];

/** Milliseconds without a new frame after which the picture no longer counts as live. */
const STILL = 4000;

/**
 * The live picture. There is one <video> for the whole app. It moves from page to page and is never made
 * anew, so the picture goes on without a gap.
 */
class Picture {
  video = document.createElement("video");
  /** The last frame, for the moment in which a new stream has not shown one yet. */
  last = document.createElement("canvas");
  /** @type {WebSocket | undefined} */
  #socket;
  /** @type {SourceBuffer | undefined} */
  #buffer;
  /** @type {ArrayBuffer[]} */
  #waiting = [];
  /** @type {(state: string) => void} */
  #tell = () => {};
  #address = "";
  #state = "";
  #tries = 0;
  #again = 0;
  #seen = 0;

  constructor() {
    const { video, last } = this;
    video.muted = true;
    video.autoplay = true;
    video.playsInline = true;
    video.disableRemotePlayback = true;
    video.tabIndex = -1;
    video.setAttribute("aria-hidden", "true");
    last.setAttribute("aria-hidden", "true");
    last.hidden = true;
    const frame = () => {
      this.#seen = performance.now();
      if (this.#state !== "live") {
        this.#say("live");
        last.hidden = true;
      }
      video.requestVideoFrameCallback(frame);
    };
    video.requestVideoFrameCallback(frame);
    setInterval(() => this.#look(), 1000);
  }

  /** @param {(state: string) => void} tell Is told "live", "waiting" or "none". */
  listen(tell) {
    this.#tell = tell;
  }

  /** @param {string} state */
  #say(state) {
    if (this.#state === state) return;
    this.#state = state;
    this.#tell(state);
  }

  /**
   * Puts the picture into a place on a page.
   * @param {Element} place
   */
  move(place) {
    for (const part of [this.last, this.video]) {
      if (part.parentNode === place) continue;
      if (part.isConnected && "moveBefore" in place) {
        place.moveBefore(part, null);
      } else {
        place.append(part);
      }
    }
    if (this.video.paused && this.#buffer) this.video.play().catch(() => {});
  }

  /** @param {string} address */
  start(address) {
    if (this.#address === address) return;
    this.stop();
    this.#address = address;
    this.#open();
  }

  stop() {
    this.#address = "";
    clearTimeout(this.#again);
    this.#close();
    this.#tries = 0;
    this.#say("waiting");
  }

  #open() {
    const socket = new WebSocket(this.#address);
    this.#socket = socket;
    socket.binaryType = "arraybuffer";
    socket.onmessage = ({ data }) => {
      if (typeof data === "string") {
        this.#begin(JSON.parse(data));
      } else {
        this.#waiting.push(data);
        this.#feed();
      }
    };
    socket.onclose = () => {
      if (this.#socket !== socket) return;
      this.#say("waiting");
      this.#tries += 1;
      this.#again = setTimeout(() => this.#open(), Math.min(500 * 2 ** this.#tries, 10000));
    };
  }

  #close() {
    const socket = this.#socket;
    this.#socket = undefined;
    socket?.close();
    this.keep();
    this.#buffer = undefined;
    this.#waiting = [];
    if (this.video.src) {
      this.video.removeAttribute("src");
      this.video.load();
    }
  }

  /**
   * The service says what follows.
   * @param {"nothing" | { starts: { kind: string } }} stream
   */
  #begin(stream) {
    this.keep();
    this.#buffer = undefined;
    this.#waiting = [];
    this.#tries = 0;
    if (stream === "nothing") {
      this.#say("none");
      return;
    }
    this.#say("waiting");
    const { kind } = stream.starts;
    // @ts-expect-error On an iPhone there is only the managed one, and the types do not know it.
    const media = new (globalThis.MediaSource ?? globalThis.ManagedMediaSource)();
    const address = URL.createObjectURL(media);
    media.addEventListener("sourceopen", () => {
      URL.revokeObjectURL(address);
      const buffer = media.addSourceBuffer(kind);
      buffer.addEventListener("updateend", () => this.#feed());
      this.#buffer = buffer;
      this.#feed();
    }, { once: true });
    this.video.src = address;
    this.video.play().catch(() => {});
  }

  #feed() {
    const buffer = this.#buffer;
    if (!buffer || buffer.updating) return;
    try {
      const next = this.#waiting.shift();
      if (next) {
        buffer.appendBuffer(next);
        return;
      }
      const { video } = this;
      const { buffered } = buffer;
      if (buffered.length === 0) return;
      // The stream can begin late, and a slow line leaves holes in it. The picture would wait there.
      for (let at = 0; at < buffered.length; at += 1) {
        if (buffered.end(at) <= video.currentTime + 0.05) continue;
        if (buffered.start(at) > video.currentTime) video.currentTime = buffered.start(at);
        break;
      }
      const start = buffered.start(0);
      if (video.currentTime - start > 20) buffer.remove(start, video.currentTime - 8);
    } catch {
      // The browser gave the stream up. A new connection begins with a new one.
      this.#socket?.close();
    }
  }

  /** Once a second: stay close behind the present, and notice when nothing comes any more. */
  #look() {
    const { video } = this;
    const { buffered } = video;
    const newest = buffered.length - 1;
    if (newest >= 0) {
      const behind = buffered.end(newest) - video.currentTime;
      if (behind > FAR) {
        video.currentTime = Math.max(buffered.start(newest), buffered.end(newest) - 0.3);
      }
      video.playbackRate = behind > LATE ? 1.1 : 1;
    }
    if (this.#state === "live" && !document.hidden && performance.now() - this.#seen > STILL) {
      this.keep();
      this.#say("waiting");
    }
  }

  /** Copies the frame that is shown now, so that it stays when the stream goes. */
  keep() {
    const { video, last } = this;
    if (video.readyState < 2 || video.videoWidth === 0) return;
    last.width = Math.min(video.videoWidth, 1280);
    last.height = Math.round((last.width * video.videoHeight) / video.videoWidth);
    last.getContext("2d")?.drawImage(video, 0, 0, last.width, last.height);
    last.hidden = false;
  }

  /**
   * The last frame as a small picture, for the next time the app is opened.
   * @returns {Promise<Blob | null>}
   */
  photo() {
    this.keep();
    const { last } = this;
    if (last.width === 0 || last.hidden) return Promise.resolve(null);
    if (this.#state === "live") last.hidden = true;
    return new Promise((done) => last.toBlob(done, "image/webp", 0.8));
  }
}

const picture = new Picture();

/**
 * "wifi", "cellular", or nothing when the phone does not say.
 * @returns {string}
 */
function network() {
  // @ts-expect-error Not in the types.
  const { type, saveData } = navigator.connection ?? {};
  if (saveData) return "cellular";
  return type === "wifi" || type === "ethernet" || type === "cellular" ? type : "";
}

/** @type {WakeLockSentinel | undefined} */
let lock;
let stays = false;

/** Android takes the lock away whenever the app is put aside. */
async function hold() {
  if (!stays || document.hidden || (lock && !lock.released)) return;
  // Refused when the battery is low. Then the screen goes dark as usual.
  lock = await navigator.wakeLock?.request("screen").catch(() => undefined);
  if (!stays) lock?.release();
}
document.addEventListener("visibilitychange", hold);

/**
 * Keeps the screen on, or lets it go dark again.
 * @param {boolean} on
 */
function awake(on) {
  stays = on;
  if (on) hold();
  else lock?.release();
}

let turned = false;

/**
 * Turns the page on its side and hides Android's own bars, or undoes both. Android may refuse either, and
 * then the page stays as it is.
 * @param {boolean} on
 */
async function turn(on) {
  if (turned === on) return;
  turned = on;
  /** @type {any} Only browsers on phones can turn a page, so the types do not know it. */
  const way = screen.orientation;
  if (on) {
    await document.documentElement.requestFullscreen({ navigationUI: "hide" }).catch(() => {});
    if (turned) await way.lock?.("landscape").catch(() => {});
  }
  // Either it was asked for, or somebody has left the page again before Android was done.
  if (!turned) {
    way.unlock?.();
    if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
  }
}

/** @param {() => void} tell Is told when Android's own gesture has ended it. */
function watchTurn(tell) {
  document.addEventListener("fullscreenchange", () => {
    if (!turned || document.fullscreenElement) return;
    turn(false);
    tell();
  });
}

let renewing = false;

/** The service speaks another version than these pages. Fetches the newest ones and opens them, once. */
async function renew() {
  if (renewing) return;
  renewing = true;
  const worker = navigator.serviceWorker;
  worker?.addEventListener("controllerchange", () => location.reload(), { once: true });
  const known = await worker?.getRegistration();
  if (known) await known.update().catch(() => {});
  // Without a worker the pages come from the service itself. They were only open for too long.
  else if (performance.now() > 60000) location.reload();
}

Object.assign(globalThis, { phone: { picture, network, awake, turn, watchTurn, renew } });
