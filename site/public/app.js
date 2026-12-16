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

all("[data-en]").forEach((item) => {
  item.dataset.pl = item.textContent;
});
function setLanguage(lang) {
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
}
all(".langs button").forEach((button) => {
  button.onclick = () => {
    setLanguage(button.lang);
    try {
      localStorage.setItem("sputnik-language", button.lang);
    } catch {}
  };
});
let initial = "pl";
try {
  if (localStorage.getItem("sputnik-language") === "en") initial = "en";
} catch {}
setLanguage(initial);

const hero = one(".hero");
new IntersectionObserver(([entry]) => {
  hero.toggleAttribute("data-in-view", entry.isIntersecting);
}).observe(hero);
