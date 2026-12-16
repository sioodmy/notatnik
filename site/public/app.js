const one = (selector) => document.querySelector(selector);
const all = (selector) => document.querySelectorAll(selector);
const modal = one("dialog");

all("[data-download]").forEach((button) => {
  button.onclick = () => modal.showModal();
});
one(".close").onclick = () => modal.close();
modal.onclick = (event) => {
  if (event.target !== modal) return;
  const rect = modal.getBoundingClientRect();
  if (
    event.clientX < rect.left ||
    event.clientX > rect.right ||
    event.clientY < rect.top ||
    event.clientY > rect.bottom
  )
    modal.close();
};

let lang = "pl";
// A quiet synthesised radio pulse, started only by a user gesture.
const sound = one("#sound");
let audio;
let timer;
function pulse() {
  const now = audio.currentTime;
  const tone = audio.createOscillator();
  const gain = audio.createGain();
  tone.frequency.value = 840;
  gain.gain.setValueAtTime(0, now);
  gain.gain.linearRampToValueAtTime(0.035, now + 0.025);
  gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.32);
  tone.connect(gain).connect(audio.destination);
  tone.start(now);
  tone.stop(now + 0.33);
}
function soundLabel() {
  sound.setAttribute("aria-pressed", Boolean(timer));
  one("#sound span").textContent =
    lang === "pl" ? (timer ? "Dźwięk wł." : "Dźwięk wył.") : timer ? "Sound on" : "Sound off";
}
sound.onclick = () => {
  if (timer) {
    clearInterval(timer);
    timer = null;
  } else {
    audio ??= new AudioContext();
    audio.resume();
    pulse();
    timer = setInterval(pulse, 1250);
  }
  soundLabel();
};
document.addEventListener("visibilitychange", () => {
  if (document.hidden && timer) sound.click();
});
[3, 7, 13, 6, 16, 20, 9, 13, 5, 9, 3].forEach((size, i) => {
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", "M" + (i * 4 + 2) + " " + (11 - size / 2) + "v" + size);
  path.style.animationDelay = -i * 0.22 + "s";
  sound.querySelector("svg").append(path);
});

all("[data-en]").forEach((item) => {
  item.dataset.pl = item.textContent;
});
function setLanguage(next) {
  lang = next;
  document.documentElement.lang = lang;
  document.title = lang === "pl" ? "Sputnik — Notatki bez chmury" : "Sputnik — Notes without the cloud";
  all(".langs button").forEach((button) => button.setAttribute("aria-pressed", button.lang === lang));
  all("[data-en]").forEach((item) => {
    item.textContent = item.dataset[lang];
  });
  one(".close").setAttribute("aria-label", lang === "pl" ? "Zamknij" : "Close");
  one("#showcase").setAttribute(
    "aria-label",
    lang === "pl"
      ? "Wpisanie daty w notatce, wydarzenie w kalendarzu i wyszukiwanie po skrócie."
      : "Typing a date in a note, the calendar event and fuzzy search.",
  );
  soundLabel();
}
all(".langs button").forEach((button) => {
  button.onclick = () => {
    setLanguage(button.lang);
    try {
      localStorage.setItem("sputnik-language", lang);
    } catch {}
  };
});
let initial = "pl";
try {
  if (localStorage.getItem("sputnik-language") === "en") initial = "en";
} catch {}
setLanguage(initial);
