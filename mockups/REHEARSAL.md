# Notatnik — próba interakcji

Otwórz `notatnik.html` bez serwera. Trzy widoki mają wspólne dane w pamięci
jednej karty. Odświeżenie przywraca przykłady. Dzień demonstracyjny: 14.04.2027.

- Wzorzec: Stageshow `device-pair`. Zamiast nakładać telefon na tekst, rozdzielono okno i dwa telefony. Ramki i wiersze są osadzone statycznie.
- Wyszukiwanie: `⌘/Ctrl + K` → `Kioto` → `↓` → `Enter`. Sprawdzono zakres notatnika, podgląd wiersza, brak polskich znaków i skrócone zapytania.
- Edycja: zmiana daty, przejście z kalendarza do tekstu, formatowanie, wstawienie zdjęcia, nowa notatka na dole, zmiana kolejności i widok „Wszystkie”.
- Prywatność: kłódka → demonstracyjny PIN `1234` lub hasło `kioto`. Widok prywatnych notatek odblokowuje się oddzielnie na każdym ekranie.

W Chromium sprawdzono układ m.in. przy 390, 728 i 1180 px oraz obsługę
klawiatury i symulowanego dotyku. Po pierwszym przeglądzie poprawiono kadr
zdjęcia, odstępy nad dolnym paskiem i wysokość podglądu podczas zmiany wyniku.
Próba kadrów `film --gate` przeszła; pozostawiono typograficzne odstępy wewnątrz
skrótu, dat i etykiety miesiąca. Obejrzano też klatki otwierania wyszukiwarki,
zmiany wyniku i wyboru daty. Ruch jest wywoływany interakcją, nie ma pętli.

Nie testowano na fizycznych urządzeniach ani w Safari. To makieta, bez trwałego
zapisu, szyfrowania, biometrii, silnika ripgrep i połączeń sieciowych.


## Zmiana: podglądy i osobny ekran notatki

- Lista jest tylko do odczytu. Kliknięcie tytułu, treści lub „Otwórz notatkę”
  otwiera pełny ekran. Wyjątkiem są checkboxy todo, działające bez otwierania.
- Podgląd treści ma limit 210 px na desktopie i 230 px na telefonie.
  Tylko treść przekraczająca limit dostaje fade i „Pokaż więcej”.
- Edycja tytułu, treści, emoji, formatowania, dat i obrazów odbywa się w ekranie
  notatki. Nowa notatka od razu otwiera edytor. „Gotowe”, powrót lub Escape
  przywracają poprzedni widok i jego pozycję przewijania.
- Wyszukiwarka i kalendarz otwierają pełną notatkę przy wskazanym fragmencie.
- Sprawdzono w Chromium przy 1180, 728 i 390 px: brak edytowalnych treści na
  liście, limit wysokości, zmianę checkboxa bez nawigacji, edycję i powrót,
  dodanie notatki na końcu, zmianę i wstawienie daty, wyszukiwanie i powrót do
  kalendarza. Brak błędów JavaScript. Obejrzano widok listy i pełnej notatki.


## Zmiana: albumy i przeglądanie jak relacje

- Blok albumu przechowuje tytuł i wiele zdjęć. W liście notatek ma mały podgląd
  z okładką, tytułem i liczbą zdjęć; w otwartej notatce — pasek trzech zdjęć.
- Kliknięcie albumu otwiera widok relacji. Zdjęcia zachowują pełny kadr, a tło
  wypełnia rozmyta wersja zdjęcia. Są paski postępu, licznik, pauza, strzałki,
  przechodzenie kliknięciami, gest poziomy oraz zamknięcie gestem w dół / Escape.
- Automatyczne przejście co 5 sekund zatrzymuje się na ostatnim zdjęciu.
  Przytrzymanie zdjęcia wstrzymuje czas; ukryta karta go nie nalicza. Ustawienie
  ograniczonego ruchu wyłącza automatyczne odtwarzanie na starcie.
- Tworzenie: otwórz notatkę, ustaw kursor w treści, wybierz ikonę zdjęcia z paska
  formatowania. Wpisz tytuł i wybierz wiele zdjęć. Ołówek przy albumie pozwala
  zmienić tytuł, dodać zdjęcia lub usunąć wybrane. Zmiany zatwierdza „Zapisz album”.
- Sprawdzono w Chromium przy 1180, 728 i 390 px: utworzenie albumu z dwóch
  plików, dopisanie i usunięcie zdjęcia, zmianę tytułu, przeglądanie z listy
  bez otwierania edytora, powrót, strzałki, paski postępu i gest poziomy.
  Osobno sprawdzono automatyczne przejścia, pauzę, wznowienie spacją, zatrzymanie
  na końcu i zwolnienie animacji po zamknięciu. Dotychczasowe próby listy,
  dat, wyszukiwarki i kalendarza również przeszły. Brak błędów JavaScript.
- Zdjęcia demonstracyjne: Unsplash (photo-1545569341-9eb8b30979d9,
  photo-1493976040374-85c8e12f0c0e, photo-1490806843957-31f4c9a91c65).
  Wszystkie są osadzone w HTML; wybrane własne pliki żyją w pamięci karty.
- Przejrzano kadry albumu na desktopie i telefonie. Analiza statyczna `film
  --gate` zgłasza również zasłonięte elementy pod warstwą relacji (porównuje
  pozycję ukrytego „Szukaj” z nagłówkiem albumu), więc obecny kadr nie przechodzi
  tego automatycznego progu. Limit podglądu, przycięcie rozmytego tła i pełny
  ekran relacji na telefonie są zamierzone. Ocena ruchu opiera się na próbach
  interakcji w Chromium, nie na tym statycznym progu.

## Zmiana: głosówki, ustawienia i rutyny dat

- Głosówka jest blokiem w treści notatki: odtwarzanie/pauza, przewijanie po
  fali oraz prędkość 1 / 1,5 / 2×. Na liście notatek można jej słuchać.
- Na telefonie otwarta notatka ma szybki przycisk „Nagraj” bez otwierania
  klawiatury. W trakcie edycji mikrofon znajduje się na pasku formatowania.
  Nagrywanie: jeden dotyk → pauza/wznowienie → stop → odsłuch → wstawienie.
  Anulowanie i zakończenie zatrzymują ścieżki mikrofonu. W razie braku dostępu
  do mikrofonu dostępny jest plik audio i wyraźnie opisany syntetyczny przykład.
- Nagrywanie i odtwarzanie korzystają z MediaRecorder / Audio. Testy Chromium
  używały sztucznego urządzenia audio; fizycznego mikrofonu ani Safari/iOS
  nie sprawdzano. Osadzenie w ramce może wymagać uprawnienia hosta do mikrofonu.
- Desktop ma klasyczną galerię: pełny kadr, strzałki, miniatury i powiększenie.
  Widok relacji pozostał na telefonie.
- Uśpione media mają lekko rozmyte miniatury/fale, a otwieranie przywraca je
  światłem i ruchem fali. Polityka: 7/14/30/90 dni bez otwierania/odtwarzania
  lub wyłączenie. Stan i opóźnienie przywracania są symulacją UI, bez redukcji
  bajtów i bez obietnicy odzyskania jakości po kompresji stratnej. Przykładowe
  album i głosówka mają 45 dni nieaktywności, by pokazać ten stan od razu.
- Ustawienia: zębatka w sidebarze; na telefonie Biblioteka → Ustawienia.
  Trzy motywy (jasny, ciemny, różany), polski/angielski i eksport/import JSON.
  Preferencje są zapamiętywane w localStorage, jeśli przeglądarka je udostępnia.
- Eksport osadza obrazy i audio, również pliki wybrane z urządzenia. Plik
  obejmuje także ukryte notatki; w tej makiecie nie jest szyfrowany. Import
  dodaje osobne notatniki i przywraca preferencje, zachowując istniejące dane.
  HTML importu jest filtrowany; skrypty, event handlery i obce URL-e są odrzucane.
- Picker daty: zaznacz dzień, wybierz „Powtarzaj”, zatwierdź „Gotowe”. Presety:
  codziennie, co 3 dni, co tydzień, co 2 tygodnie, co miesiąc. Własny rytm:
  liczba 1–365 i dni/tygodnie/miesiące. Escape odrzuca niezapisane zmiany.
- Kalendarz generuje wystąpienia rutyny i prowadzi do oryginalnego fragmentu;
  nie kopiuje notatki ani nie resetuje checkboxów. Miesięczny rytm z 31. dnia
  przycina krótszy miesiąc i wraca do 31. w kolejnym. Interwały dzienne zachowują
  daty przy zmianie czasu. Przykład: „Spisać liczniki” w Mieszkaniu, co miesiąc.
- Przeszły próby Chromium: galeria i zoom, odtwarzanie audio, przywracanie,
  motywy i języki, progi nieaktywności, eksport/import z osadzonymi mediami,
  błędny/złośliwy import, odmowa mikrofonu oraz pełny cykl nagrania z pauzą,
  odsłuchem i zwalnianiem mikrofonu. Rutyny sprawdzono przy 1180 i 390 px,
  w tym wstawienie nowego tagu, zmianę/usunięcie rytmu, kontekst w kalendarzu,
  import, Enter, zmianę czasu i końce miesięcy. Brak błędów JavaScript.
