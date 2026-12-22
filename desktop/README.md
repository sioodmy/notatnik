# Sputnik — Linux i Windows

Natywna aplikacja Rust/GPUI. Nie wymaga przeglądarki, konta ani połączenia
sieciowego do pracy lokalnej. `desktop/` jest samodzielnym pakietem; potrzebuje
sąsiedniego katalogu `core/`.

## Instalacja i uruchomienie

Na Linuksie z Nix uruchom `nix run .` z katalogu repozytorium lub zainstaluj
paczkę przez `nix profile install .`. Paczka zawiera aplikację, demona
`sputnik-sync`, interpreter Pythona i skrypty Kartki oraz OCR. Flake obsługuje
Linux x86_64 i aarch64.

Na NixOS zaimportuj `notatnik.nixosModules.default` z tego flake'a
i ustaw `programs.sputnik.enable = true`. Włącza to usługę systemd użytkownika,
która rusza przy logowaniu. Przy instalacji przez profil Nix tę samą usługę
można włączyć na koncie poleceniem:

```sh
systemctl --user enable --now ~/.nix-profile/lib/systemd/user/sputnik-sync.service
```

Windows x64: uruchom `sputnik-desktop-setup.exe` z wydania desktopowego.
Instalator Inno Setup działa na koncie użytkownika, dodaje skrót w menu Start,
uruchamia demona przy logowaniu i zatrzymuje go przed aktualizacją lub
odinstalowaniem. Odinstalowanie pozostawia bibliotekę użytkownika. Do
opcjonalnych funkcji Kartki na Windows zainstaluj Pythona i pakiety z
`sheet/requirements.txt`. Interpreter można wskazać przez
`NOTATNIK_SHEET_PYTHON`.

Dostępne jest też archiwum linuksowe z CI. Rozpakuj je w całości i uruchom
`sputnik-desktop`. Aplikacja uruchamia demona przy pierwszym otwarciu także
bez skonfigurowanego autostartu. Demon nasłuchuje dla udostępnionych
notatników i cyklicznie synchronizuje połączone notatniki po zamknięciu okna.
Polecenie `sputnik-sync --stop` zatrzymuje ręcznie uruchomiony proces.

Dane lokalne pozostają w `$XDG_DATA_HOME/notatnik` (domyślnie
`~/.local/share/notatnik`) lub `%LOCALAPPDATA%\Notatnik\data`. Do przenoszenia
używaj kopii JSON w Ustawieniach. Zwykłe notatki w kopii można odczytać bez
hasła, a sejf pozostaje zaszyfrowany. Import dodaje oddzielne notatniki
i przywraca preferencje.

## Budowanie lokalne

Na Linuksie użyj `nix develop` z katalogu repozytorium. Poza Nix aplikacja
wymaga sterownika z obsługą Vulkan, Wayland lub X11, fontconfig, xkbcommon,
ALSA oraz portalu plików XDG. Listę pakietów dla Ubuntu zawiera
[workflow](../.github/workflows/desktop.yml). Na Windows wybierz stabilny
toolchain MSVC i Visual Studio Build Tools z C++ i Windows SDK, w tym
`fxc.exe`. Workflow zawiera też kroki złożenia i sprawdzenia instalatora.

W katalogu `desktop/`:

```sh
cargo check --locked --all-targets -j 2
cargo run --locked --release -j 2
```

## Praca z notatkami

- `Ctrl+N` otwiera nową notatkę. `Ctrl+S`, „Gotowe”, „Wróć” lub `Esc` zapisują
  zmiany i wracają do listy. „Odrzuć” pozwala wycofać szkic. Lista jest
  podglądem; można zaznaczać zadania, otwierać zdjęcia i słuchać nagrań.
- `Ctrl+K` na liście otwiera wyszukiwanie. Wybierz zakres, użyj `↑` / `↓`
  i `Enter`, aby przejść do odpowiedniego wiersza. Kliknij datę w pasku
  bocznym, aby zobaczyć wystąpienia z różnych notatników.
- W wyszukiwarce `Ctrl+K` wpisz fragment tekstu lub opis zdjęcia, np. „filiżanka kawy”.
  Trafienia tekstowe i zdjęcia pojawiają się w jednej liście, a prawa kolumna
  pokazuje podgląd zaznaczonego wyniku. Wybierz zdjęcie, aby otworzyć je w galerii.
  Na liście możesz przeszukać wybrany notatnik lub wszystkie dostępne notatki.
  W edytorze wyszukiwanie obejmuje tekst i albumy otwartej notatki.
  [SigLIP2 SO400M Patch14 384](https://huggingface.co/google/siglip2-so400m-patch14-384)
  pobiera około 1,2 GB wag ONNX w tle od pierwszego startu aplikacji.
  Postęp widać na pasku obok wyszukiwarki. Przerwane
  pobieranie wznawia się przy następnym uruchomieniu.
  Indeksowanie zapisanych zdjęć działa w tle. Aplikacja zapisuje wektory
  zwykłych zdjęć lokalnie i liczy je ponownie po zmianie pliku. Wektory
  prywatnych zdjęć pozostają w pamięci, którą aplikacja zwalnia przy
  zamykaniu sejfu. Wyszukiwanie korzysta z gotowych wektorów zdjęć.
  Silnik wymaga Pythona.
  Możesz wskazać interpreter przez `NOTATNIK_IMAGE_SEARCH_PYTHON`.
  Aplikacja przetwarza zdjęcia i opisy lokalnie.
- W edytorze używaj paska formatowania lub składni tekstowej, np. `- [ ] Plan`.
  `Ctrl+B` i `Ctrl+I` obejmują zaznaczenie znacznikami. „Podgląd” pokazuje
  sformatowaną treść. Pole obok tytułu służy do wklejania emoji.
- Przycisk **Wstaw link** i `Ctrl+Shift+K` otwierają wyszukiwanie w bieżącym
  notatniku. Kliknij wiersz w podglądzie lub zatwierdź wybrany wynik klawiszem
  `Enter`. Wklejony adres HTTP lub HTTPS pojawia się jako chip z krótką etykietą.
- „Data” otwiera wbudowany kalendarz. W sekcji „Powtarzaj” wybierz gotowy
  rytm lub ustaw odstęp przyciskami `−` / `+` i wybierz jednostkę.
  „Gotowe” wstawia datę w miejscu kursora. Istniejące daty można edytować
  przyciskami pod tekstem. „Nie powtarzaj” wyłącza powtórzenia, `Esc` anuluje.
- Albumy przyjmują JPEG, PNG, GIF i WebP. Kliknij zdjęcie, aby otworzyć
  galerię z miniaturami, strzałkami i powiększaniem. Głosówkę można nagrać
  z mikrofonu, zatrzymać, odsłuchać i wstawić lub wybrać plik audio. Ikona
  transkrypcji na karcie głosówki uruchamia lokalny model
  [NVIDIA Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)
  (CC BY 4.0), który automatycznie rozpoznaje język, w tym polski.
  Na Linuxie ARM64 aplikacja najpierw próbuje Apple Neural Engine, jeśli działa
  [omarchy-ane](https://github.com/mattmireles/omarchy-ane) i jest dostępne
  [`mlx-omarchy-parakeet`](https://github.com/joshuaswarren/omarchy-mlx/blob/main/docs/parakeet.md#installed-product-wheel).
  Pierwsze użycie pobiera model Core ML (~480 MB). Instalacja ANE wymaga także
  `glslc` lub `glslangValidator` oraz `soundfile` lub `ffmpeg` i `ffprobe`.
  W razie braku ANE lub błędu aplikacja używa sherpa-onnx na CPU i przy
  pierwszym ręcznym uruchomieniu pobiera model INT8 (~670 MB).
  `NOTATNIK_PARAKEET_BACKEND=cpu` pomija próbę użycia ANE.
  Gotowe transkrypcje są zapisywane przy nagraniu i przeszukiwane z `Ctrl+K`.
- Przycisk **PDF** w edytorze dołącza dokumenty PDF (do limitu 24 MiB na
  notatnik) z automatyczną ekstrakcją tekstu ze stron i wbudowaną przeglądarką
  PDF z kolorami motywu i przełącznikiem oryginalnych kolorów. `Ctrl+F` pokazuje
  trafienia i podpowiedzi, `Tab` przyjmuje pierwszą podpowiedź, a `Enter`
  przechodzi do następnego trafienia. Narzędzia **Rysuj** i **Zakreśl**
  zapisują adnotacje razem z notatką. Zapis kopii PDF dołącza je do dokumentu.
- **Magiczny ołówek (GLM-OCR)** na Kartce również automatycznie korzysta z
  `mlx-omarchy` na GPU (`mlx-community/GLM-OCR-4bit`, ~1,2 GB) z pełnym
  fallbackiem na wbudowany `llama-server` (`NOTATNIK_OCR_BACKEND=mlx|llama`).
- Edytor automatycznie poprawia wybrane polskie literówki po wpisaniu spacji
  lub interpunkcji. Oczywiste znaki przestankowe koryguje też po krótkiej pauzie.
  Następny Backspace przywraca poprzedni zapis. Kliknięcie
  podkreślenia pokazuje korektę lub synonimy odmienione do zdania. Opcja
  **Odrzuć** usuwa podkreślenie tego wystąpienia w otwartej notatce.
  [Źródła i licencje](assets/proofreading/README.md).
- Kliknij kłódkę notatnika i ustaw osobne hasło lub 6-cyfrowy PIN. Kłódka
  przy tytule notatki zmienia jej widoczność. Ukrycie notatki, przejście do
  innej aplikacji lub 5 minut bezczynności zamyka sejf. Nie można w ten sposób
  cofnąć treści udostępnionych wcześniej.

## Kartka

W edytorze notatki wybierz **Kartka**. Otworzy się natywny, pełnoekranowy
edytor GPUI z kartką szerokości A4 przewijaną bez końca w dół (z opcjonalnym
tłem: kropki, kratka, linie lub czysta strona oraz delikatnymi liniami podziału
stron A4). Pióro jest od razu aktywne i obsługuje próbkowanie nacisku,
stabilizację pisma, końcówki (pióro, pióro wieczne, pędzel, zakreślacz) oraz
prostowanie linii po przytrzymaniu lub z `Shift`. **Gumka** na doku obsługuje
tryb usuwania całych kresek z podglądem na żywo oraz tryb precyzyjny (rozcina
kreskę w miejscu przejścia). **Cofnij** i **Ponów** działają z paska oraz
skrótami `Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y`. Pod przyciskiem **+** znajdziesz
obliczenia, tekst, obrazy (lub wklejanie `Ctrl+V`), kształty, tło kartki i
znaczniki spisu treści.

**ƒx** na pasku (lub klawisz `M` / `=` albo wstawienie obliczenia) pozwala
pisać matematykę bezpośrednio na kartce — bez wyskakujących okien dialogowych.
Wpisz naturalne wyrażenie w stylu WolframAlpha i naciśnij `Enter` (lub
`Shift+Enter`, aby od razu wpisać kolejny wiersz pod spodem). Zmienne
(`R = 4 kOhm`, `U = 12 V`), funkcje (`f(x) = 2x^2 + 3x`) i równania
(`U = I * R`, `x^2 - 5x + 6 = 0`, `2x + y = 5, x - y = 1`, `y' = -2y`) są
rozpoznawane automatycznie. Silnik SymPy automatycznie upraszcza jednostki SI i
elektryczne (`12V / 4kOhm`, `47Ω + j*(2π*1kHz*10mH - 1/(2π*1kHz*1uF))`,
`1kΩ || 500Ω`, `230 ∠ 30°`, `36 km/h in m/s`), liczy pochodne i całki
(`d/dx sin(x)^2`, `int_0^3 x^2 dx`, `lim x->0 sin(x)/x`, `sum k=1..oo 1/k^2`,
`laplace exp(-2t)`), macierze (`[[2,1],[1,2]]^-1`, `det [[2,1],[1,2]]`) i
wykresy (`plot sin(x), cos(x) from -pi to pi`). Dwuklik w obliczenie edytuje je
na miejscu. Przy zmianie wzoru oraz kończeniu edycji SymPy przelicza pola od
góry (limit 15 s).

### Magiczny ołówek (lasso OCR: zakreśl pismo → tekst lub obliczenia)

Pisanie odręczne odbywa się zawsze zwykłym piórem. Ikona **Magicznego ołówka**
obok pióra w doku (skrót `K` lub `Ctrl+Shift+O`) uruchamia tryb lassa OCR:
zakreśl pętlą dowolne napisane wcześniej fragmenty (tekst albo wzór), aby
przekazać je do wbudowanego modelu [GLM-OCR](https://huggingface.co/zai-org/GLM-OCR).
Silnik startuje sam w tle (~1,4 GB wagi do `~/.cache/notatnik/models/glm-ocr`),
a po 8 minutach bezczynności automatycznie zwalnia pamięć RAM.
Sputnik ładuje dołączony polski adapter GLM-OCR przy każdym uruchomieniu
silnika. Adapter obsługuje tekst techniczny, macierze i wzory z analizy.

- Rozpoznany tekst zastępuje zakreślone kreski odręcznym krojem pisma
  (`Kalam`), a rozpoznane wzory trafiają do silnika SymPy razem ze zmiennymi
  zdefiniowanymi wyżej na kartce (`R = 4 kΩ`, potem odręczne `U = I·R`).
  Gdy rozpoznany wzór da się złożyć, a SymPy go nie obsługuje, Sputnik
  umieszcza na kartce sam zapis matematyczny.
- Polski tekst przechodzi lokalną korektę typowych pomyłek liter i znaków
  diakrytycznych na podstawie [listy słów KWJP100](sheet/ocr_data/README.md).
  Lista odmian SJP.PL chroni poprawnie odczytane słowa.
  Gdy aplikacja nie może odczytać wzoru, zachowuje odręczne kreski.
- `Esc` przerywa aktywne rozpoznawanie bez zmian w piśmie. Jedno `Ctrl+Z`
  (albo **Cofnij** w powiadomieniu) przywraca wszystkie zakreślone kreski.

W polskim edytorze ContextGRU-LM podkreśla literówki na podstawie
sąsiednich słów. Kliknięcie podkreślenia pokazuje propozycję poprawki.
Jednoznaczne literówki poprawia już po wpisaniu spacji lub znaku
interpunkcyjnego. Naciśnięcie Backspace zaraz po zmianie ją cofa.
Model jest dołączony do aplikacji i działa lokalnie.

**Gotowe** przenosi kartkę do szkicu notatki. Podczas pracy edytor przekazuje
zmienioną scenę i jej podgląd do otwartego szkicu co pięć sekund. Zamknięcie
notatki zapisuje ją zwykłą ścieżką Sputnika. Edytowalna scena i obrazy
kolejnych stron podlegają temu samemu limitowi multimediów, szyfrowaniu,
synchronizacji i eksportowi co pozostałe załączniki. Telefon wyświetla
strony pionowo w trybie odczytu. Do synchronizacji kartek potrzebna jest
wersja Sputnika z obsługą tego rodzaju załącznika na obu urządzeniach.

## Połączenie dwóch urządzeń

1. Otwórz obie aplikacje w tej samej sieci LAN albo w jednej sieci Tailscale.
   Na komputerze udostępniającym wybierz notatnik i ikonę udostępniania.
2. Wybierz z listy **lokalny adres tego komputera** albo wpisz jego prywatny
   adres IP z portem, np. `192.168.1.10:43797`. Dla Tailscale użyj lokalnego
   adresu Tailscale. Włącz połączenia P2P. Nie potrzeba publicznego adresu,
   przekierowania portu, serwera pośredniczącego ani tokenu usługi.
3. Wybierz „Tylko odczyt” lub „Z edycją”, skopiuj prywatny kod i przekaż go
   wyłącznie zaufanej osobie. Kod zapewnia dostęp do **całego notatnika**,
   ale nie zawiera hasła do sejfu. Nie publikuj go i usuń z historii schowka.
4. Na drugim urządzeniu wybierz „Dołącz z kodem” i wklej kod. Sputnik
   zostanie pobrany przez bezpośrednie szyfrowane połączenie. Na komputerze
   wystarczy działający demon. W razie problemu sprawdź adres, łączność
   i zezwolenie zapory dla `sputnik-sync` na wybranym porcie w zaufanej sieci.
5. „Synchronizuj” na drugim urządzeniu pobiera i wysyła zmiany. U wystawcy
   ponawia nasłuch. Demon synchronizuje połączone notatniki także w tle,
   a otwarte okno okresowo odświeża dane bez zastępowania otwartego szkicu. „Odłącz” zachowuje lokalną kopię. U wystawcy unieważnia
   oba kody, ale nie usuwa wcześniej przekazanych kopii.
