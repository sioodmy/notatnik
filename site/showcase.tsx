import { createRoot } from "react-dom/client";
import {
  Book,
  CalendarDays,
  Check,
  ChevronLeft,
  ChevronRight,
  Ellipsis,
  FileText,
  Folder,
  Image,
  Inbox,
  Link,
  ListChecks,
  Mic,
  Search,
  Star,
  X,
} from "lucide-react";
import { Stage } from "./kit/stage";
import { Window } from "./kit/window";
import type { Act } from "./kit/act";
import "./showcase.css";

const initial = {
  typed: "",
  suggest: false,
  tag: false,
  saved: false,
  agenda: false,
  search: false,
  query: "",
  fade: false,
};
type Scene = typeof initial;

function Showcase({ en }: { en: boolean }) {
  const t = (pl: string, eng: string) => (en ? eng : pl);
  const title = t("Perseidy", "Perseids");
  const month = t("Sierpień 2027", "August 2027");
  const date = t("12 sie 2027", "Aug 12, 2027");
  const words = t("12 sierpnia", "August 12");
  const location = t("Polana pod lasem", "Forest clearing");
  const notebook = t("Astronomia", "Astronomy");
  const fullDate = t("Czwartek, 12 sierpnia", "Thursday, August 12");
  const query = "prsd";
  const noteNames = [
    title,
    t("Mapa nieba", "Sky map"),
    t("Fazy Księżyca", "Moon phases"),
    t("Sprzęt na wyjazd", "Packing list"),
  ];
  async function play(a: Act<Scene>) {
    await a.wait(650);
    a.mark("type-date");
    await a.type("typed", words, { interval: 115 });
    await a.wait(300);
    await a.set({ suggest: true });
    await a.wait(450);
    await a.click("suggestion");
    await a.set({ tag: true, suggest: false });
    await a.wait(950);
    a.mark("calendar");
    await a.click("done");
    await a.set({ saved: true });
    await a.wait(380);
    await a.click("calendar");
    await a.set({ agenda: true });
    await a.wait(2450);
    a.mark("search");
    await a.key("ctrl+k");
    await a.set({ search: true });
    await a.wait(650);
    await a.type("query", query, { interval: 270 });
    await a.wait(2450);
    await a.key("enter");
    await a.set({ agenda: false, search: false });
    await a.wait(1450);
    await a.set({ fade: true });
    await a.wait(400);
  }
  function calendar(s: Scene) {
    return (
      <div className="calendar">
        <div className="month">
          {month}
          <ChevronLeft size={16} />
          <ChevronRight size={16} />
        </div>
        <div className="days">
          {t("P W Ś C P S N", "M T W T F S S")
            .split(" ")
            .map((day, i) => (
              <b key={i}>{day}</b>
            ))}
          {Array.from({ length: 37 }, (_, i) => i - 5).map((n) => (
            <span
              key={n}
              data-target={n === 12 && !s.agenda ? "calendar" : undefined}
              className={n === 12 && s.tag ? "marked" : ""}
            >
              {n > 0 ? n : ""}
            </span>
          ))}
        </div>
      </div>
    );
  }
  function tag() {
    return (
      <span className="tag">
        <CalendarDays size={16} />
        {date}
      </span>
    );
  }
  function heading(q: string) {
    let index = 0;
    return Array.from(title, (letter, i) =>
      letter.toLowerCase() === q[index] ? (
        <mark key={i} data-index={index++}>
          {letter}
        </mark>
      ) : (
        letter
      ),
    );
  }
  function sky() {
    return (
      <div className="sky">
        {Array.from({ length: 65 }, (_, i) => (
          <i
            key={i}
            style={{
              left: ((i * 57.4) % 99) + "%",
              top: ((i * i * 3.35) % 80) + "%",
              opacity: 0.2 + (i % 8) / 11,
            }}
          />
        ))}
      </div>
    );
  }
  function picker(s: Scene) {
    const names = noteNames.filter((name) => {
      let i = 0;
      for (const c of name.toLowerCase()) if (c === s.query[i]) i++;
      return i === s.query.length;
    });
    return (
      <div className="shade" data-open={s.search}>
        <div className="picker">
          <div className="query">
            <Search size={20} />
            <span className="caret">{s.query}</span>
            {!s.query && (
              <span className="hint">{t("Szukaj tekstu lub zdjęć…", "Search text or photos…")}</span>
            )}
            <kbd>esc</kbd>
          </div>
          <div className="split">
            <div className="results">
              <small>
                {t("Wyniki", "Results")} · {names.length}
              </small>
              {names.map((name, i) => (
                <div className="result" key={name}>
                  <FileText size={17} />
                  <span>{i ? name : heading(s.query)}</span>
                </div>
              ))}
            </div>
            <div className="snippet">
              <small>
                {notebook} &nbsp; / &nbsp; {t("Wiersz 1", "Line 1")}
              </small>
              <strong>{heading(s.query)}</strong>
              <div>{tag()} &nbsp; 22:30</div>
              <div>{location}</div>
              {sky()}
            </div>
          </div>
          <div className="shortcuts">
            ↑ ↓ &nbsp; {t("Wybierz", "Select")}　 ↵ &nbsp; {t("Otwórz", "Open")}
          </div>
        </div>
      </div>
    );
  }
  return (
    <Stage
      width={1000}
      height={570}
      compact={{ below: 690, width: 390, height: 508 }}
      className="show"
      initial={initial}
      poster={{ ...initial, tag: true, search: true, query }}
      script={play}
      cursor={{ at: "done", idle: 950, ripple: true }}
      accent="#2454ed"
      greys="cool"
      fidelity="realistic"
      fill
    >
      {(s, _rect, layout) => {
        const compact = layout === "compact";
        return (
          <Window
            className="sputnik"
            title="Sputnik"
            lightsSize="large"
            sidebarWidth={246}
            sidebar={
              compact ? undefined : (
                <div className="rail">
                  <div>
                    <Search />
                    {t("Szukaj", "Search")}
                    <kbd>Ctrl K</kbd>
                  </div>
                  <div>
                    <Inbox />
                    {t("Skrzynka", "Inbox")}
                  </div>
                  <div>
                    <Star />
                    {t("Ulubione", "Favorites")}
                  </div>
                  <small>{t("Notatniki", "Notebooks")}</small>
                  <div className="selected">
                    <Book />
                    {notebook}
                  </div>
                  <div>
                    <Folder />
                    {t("Podróże", "Travel")}
                  </div>
                  {calendar(s)}
                </div>
              )
            }
            toolbar={
              <div className="tools">
                {compact && (
                  <span data-target="calendar">
                    <CalendarDays size={17} />
                  </span>
                )}
                <Ellipsis size={18} />
                <span data-target="done" style={{ opacity: s.saved ? 0 : 1 }}>
                  <Check size={15} />
                  {t("Gotowe", "Done")}
                </span>
              </div>
            }
          >
            <div className="scene" data-fade={s.fade}>
              <div className="document" data-away={s.agenda}>
                <div className="format" style={{ opacity: s.saved ? 0 : 1 }}>
                  <b>B</b>
                  <em>I</em>
                  <ListChecks />
                  <Link />
                  <Image />
                  <Mic />
                  <CalendarDays />
                </div>
                <div className="paper">
                  <strong>{title}</strong>
                  <div className="line">
                    <span>22:30 &nbsp;·&nbsp; </span>
                    {s.tag ? tag() : <span className="caret">{s.typed}</span>}
                    <span className="suggest" data-open={s.suggest}>
                      <span data-target="suggestion">{tag()}</span>
                      <X size={15} />
                    </span>
                  </div>
                  <div>{location}</div>
                  {sky()}
                </div>
              </div>
              <div className="agenda" data-away={!s.agenda}>
                {compact && calendar(s)}
                <strong>{fullDate}</strong>
                <div className="appointment">
                  <time>22:30</time>
                  <div>
                    <b>{title}</b>
                    <span>{location}</span>
                  </div>
                </div>
                {!compact && sky()}
              </div>
            </div>
            {picker(s)}
          </Window>
        );
      }}
    </Stage>
  );
}

const root = createRoot(document.getElementById("showcase")!);
function mount() {
  const lang = document.documentElement.lang;
  root.render(<Showcase key={lang} en={lang === "en"} />);
}
mount();
new MutationObserver(mount).observe(document.documentElement, { attributeFilter: ["lang"] });
