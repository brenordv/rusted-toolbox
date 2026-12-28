"use strict";

const calm = matchMedia("(prefers-reduced-motion: reduce)");
const clamp = (value) => Math.min(1, Math.max(0, value));
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

/* Everything below is set up for one motion setting. When the setting changes, the page starts again. */
calm.addEventListener("change", () => location.reload());

const wantsNewTab = (event) => event.metaKey || event.ctrlKey || event.shiftKey || event.altKey;

/* The skip link moves the focus and leaves the address alone, because the address picks the chapter. */
document.querySelector(".skip").addEventListener("click", (event) => {
  event.preventDefault();
  document.getElementById("main").focus();
});

/* ---------- The box opens while you scroll ---------- */

const hero = document.querySelector(".hero");
if (hero && !calm.matches) openTheBox();

function openTheBox() {
  const KEEP = 6; // decoded frames on each side of the current one
  const stage = hero.querySelector(".stage");
  const copy = hero.querySelector(".hero-copy");
  const end = hero.querySelector(".hero-end");
  const box = hero.querySelector(".box");
  const canvas = document.createElement("canvas");
  const context = canvas.getContext("2d", { alpha: false });
  const tall = matchMedia("(max-aspect-ratio: 1/1)");
  let frames = [];
  let bitmaps = new Map();
  let shown = 0;
  let ticking = false;

  box.append(canvas);

  function progress() {
    return clamp(-hero.getBoundingClientRect().top / (hero.offsetHeight - stage.offsetHeight));
  }

  async function load() {
    const set = tall.matches ? { name: "t", count: 40, width: 780, height: 1040 } : { name: "w", count: 60, width: 1600, height: 900 };
    const mine = (frames = new Array(set.count).fill(null));
    for (const bitmap of bitmaps.values()) bitmap?.close();
    bitmaps = new Map();
    canvas.width = set.width;
    canvas.height = set.height;
    canvas.classList.remove("on");

    const fetchFrame = async (index) => {
      const image = new Image();
      image.src = `hero/${set.name}${String(index).padStart(2, "0")}.webp`;
      try {
        await image.decode();
      } catch {
        return; // the nearest frames that did load stand in for this one
      }
      if (mine !== frames) return;
      mine[index] = image;
      wake();
    };

    const last = set.count - 1;
    const all = [...mine.keys()];
    const few = all.filter((index) => index % 8 === 0 || index === last);
    if (navigator.connection?.saveData) {
      await Promise.all([fetchFrame(0), fetchFrame(last)]);
      return;
    }
    await Promise.all(few.map(fetchFrame));
    await Promise.all(all.filter((index) => !few.includes(index)).map(fetchFrame));
  }

  /* Bitmaps are ready to draw. Only the ones near the current frame stay in memory. */
  function keepNear(center) {
    for (const [index, bitmap] of bitmaps) {
      if (Math.abs(index - center) > KEEP) {
        bitmap?.close();
        bitmaps.delete(index);
      }
    }
    for (let index = center - KEEP; index <= center + KEEP; index++) {
      if (!frames[index] || bitmaps.has(index)) continue;
      const mine = bitmaps;
      mine.set(index, null);
      createImageBitmap(frames[index]).then(
        (bitmap) => {
          if (mine === bitmaps && mine.has(index)) mine.set(index, bitmap);
          else bitmap.close();
        },
        () => {}, // without a bitmap, the image itself is drawn
      );
    }
  }

  function draw(position) {
    const exact = position * (frames.length - 1);
    let below = Math.floor(exact);
    let above = Math.ceil(exact);
    while (below >= 0 && !frames[below]) below--;
    while (above < frames.length && !frames[above]) above++;
    if (below < 0 || above >= frames.length) return;

    const nearest = exact - below < above - exact ? below : above;
    keepNear(nearest);
    const paint = (index) => context.drawImage(bitmaps.get(index) ?? frames[index], 0, 0);
    if (above - below <= 1) {
      paint(nearest);
    } else {
      // The frames between these two are not here yet, so fade from one to the other.
      paint(below);
      context.globalAlpha = (exact - below) / (above - below);
      paint(above);
      context.globalAlpha = 1;
    }
    canvas.classList.add("on");
  }

  /* The size that fills the stage and still leaves the floating tools below the header. */
  function fullScale() {
    if (tall.matches) return 1;
    const height = stage.offsetHeight;
    const full = Math.min(Math.max(height, (stage.offsetWidth * 9) / 16), height * 1.18 - 85);
    return Math.max(1, full / box.offsetHeight);
  }

  function tick() {
    const target = progress();
    const gap = target - shown;
    shown = Math.abs(gap) < 0.0008 ? target : shown + gap * 0.22;
    draw(clamp(shown / 0.9));
    box.style.scale = 1 + (fullScale() - 1) * clamp(shown / 0.9);

    const leave = clamp((shown - 0.03) / 0.15);
    copy.style.opacity = 1 - leave;
    copy.style.transform = `translateY(${-32 * leave}px)`;
    copy.style.visibility = leave === 1 ? "hidden" : "visible";
    end.style.opacity = clamp((shown - 0.72) / 0.16);

    ticking = shown !== target;
    if (ticking) requestAnimationFrame(tick);
  }

  function wake() {
    if (ticking) return;
    ticking = true;
    requestAnimationFrame(tick);
  }

  addEventListener("scroll", () => progress() !== shown && wake(), { passive: true });
  addEventListener("resize", wake);
  tall.addEventListener("change", load);
  shown = progress();
  if (document.readyState === "complete") load();
  else addEventListener("load", load, { once: true });
}

/* ---------- Demos ---------- */

const videoOf = (plate) => plate.dataset.video ?? plate.href;

function roll(plate) {
  let video = plate.querySelector("video");
  if (!video) {
    video = document.createElement("video");
    video.muted = true;
    video.loop = true;
    video.playsInline = true;
    video.tabIndex = -1;
    video.src = videoOf(plate);
    video.addEventListener("playing", () => video.classList.add("on"), { once: true });
    plate.append(video);
  }
  return video.play();
}

let resumeDemos = () => {};

const autoPlates = $$(".plate[data-auto]");
if (autoPlates.length) {
  const visible = new Set();
  const toggle = element("button", "motion");
  let paused = calm.matches;

  const label = () => {
    toggle.textContent = paused ? "Play the demos" : "Pause the demos";
  };
  const start = (plate) => {
    roll(plate).catch((error) => {
      // A browser that blocks playback leaves the posters, and the button starts the demos.
      if (error.name !== "NotAllowedError") return;
      paused = true;
      label();
    });
  };

  resumeDemos = () => {
    if (!paused) visible.forEach(start);
  };

  toggle.type = "button";
  toggle.addEventListener("click", () => {
    paused = !paused;
    label();
    for (const plate of visible) {
      if (paused) plate.querySelector("video")?.pause();
      else start(plate);
    }
  });
  label();
  document.body.append(toggle);

  const watch = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) {
          visible.add(target);
          if (!paused) start(target);
        } else {
          visible.delete(target);
          target.querySelector("video")?.pause();
        }
      }
      toggle.classList.toggle("on", visible.size > 0);
    },
    { threshold: 0.3 },
  );
  autoPlates.forEach((plate) => watch.observe(plate));
}

/* On the page with all the tools, a demo plays while the pointer is on it. */
if (matchMedia("(hover: hover)").matches && !calm.matches) {
  for (const plate of $$(".tool .plate")) {
    plate.addEventListener("pointerenter", () => roll(plate).catch(() => {}));
    plate.addEventListener("pointerleave", () => plate.querySelector("video")?.remove());
  }
}

/* A plate that links to a video opens it here, with controls. */
const players = $$(".plate:not([data-video])");
if (players.length) {
  const dialog = element("dialog", "theater");
  const name = element("p");
  const close = element("button", "", "Close");
  const foot = element("div");
  close.type = "button";
  close.addEventListener("click", () => dialog.close());
  foot.append(name, close);
  dialog.append(foot);
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close();
  });
  dialog.addEventListener("close", () => {
    dialog.querySelector("video")?.remove();
    resumeDemos();
  });
  document.body.append(dialog);

  for (const plate of players) {
    plate.addEventListener("click", (event) => {
      if (wantsNewTab(event)) return;
      event.preventDefault();
      const video = document.createElement("video");
      video.controls = true;
      video.muted = true;
      video.playsInline = true;
      video.autoplay = !calm.matches;
      video.src = plate.href;
      name.textContent = plate.dataset.name;
      dialog.setAttribute("aria-label", `Demo of ${plate.dataset.name}`);
      for (const demo of $$(".plate video")) demo.pause();
      dialog.prepend(video);
      dialog.showModal();
      close.focus();
    });
  }
}

/* ---------- Filters ---------- */

const filters = document.querySelector(".filters");
if (filters) {
  const tools = $$(".tool");
  const search = filters.querySelector("input");
  const chips = $$("button", filters);
  const count = filters.querySelector(".count");
  const none = document.querySelector(".none");

  const apply = () => {
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    const wanted = chips.filter((chip) => chip.ariaPressed === "true").map((chip) => chip.dataset.is);
    let left = 0;
    for (const tool of tools) {
      const is = tool.dataset.is.split(" ");
      const text = tool.textContent.toLowerCase();
      const match = wanted.every((want) => is.includes(want)) && words.every((word) => text.includes(word));
      tool.hidden = !match;
      if (match) left++;
    }
    count.textContent = left === 1 ? "1 tool" : `${left} tools`;
    none.hidden = left > 0;
  };

  search.addEventListener("input", apply);
  for (const chip of chips) {
    chip.addEventListener("click", () => {
      chip.ariaPressed = String(chip.ariaPressed !== "true");
      apply();
    });
  }
  filters.hidden = false;
  apply();
}

/* ---------- Chapters ---------- */

/* CSS shows the chapter that the address names. This adds the transition and moves the focus. */
const chapters = document.querySelector(".chapters");
if (chapters) {
  const headingOf = (hash) => document.getElementById(hash.slice(1)).querySelector("h2, h1");

  /* The transition follows a name, and only one element at a time can have it. */
  let carrier = null;
  const carry = (node) => {
    if (carrier) carrier.style.viewTransitionName = "";
    carrier = node;
    if (node) node.style.viewTransitionName = "pain";
  };

  for (const link of $$('main a[href^="#"]')) {
    link.addEventListener("click", (event) => {
      if (wantsNewTab(event)) return;
      event.preventDefault();
      const heading = headingOf(link.hash);
      const go = () => {
        location.hash = link.hash;
        heading.focus({ preventScroll: true });
      };
      if (calm.matches || !document.startViewTransition) {
        go();
        return;
      }
      carry(link);
      const transition = document.startViewTransition(() => {
        go();
        carry(heading);
      });
      transition.ready.catch(() => {}); // a newer click skips this transition
      transition.finished.finally(() => carrier === heading && carry(null));
    });
  }
}

/* ---------- Copy buttons ---------- */

if (navigator.clipboard) {
  for (const block of $$(".cmd[data-copy]")) {
    const text = block.textContent.trim();
    const button = element("button", "copy", "Copy");
    button.type = "button";
    button.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(text);
        button.textContent = "Copied";
      } catch {
        button.textContent = "Not copied";
      }
      setTimeout(() => (button.textContent = "Copy"), 1600);
    });
    block.classList.add("can-copy");
    block.append(button);
  }
}
