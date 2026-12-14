# Sputnik — Linux i Windows

Natywna aplikacja Rust/GPUI. Nie wymaga przeglądarki, konta ani połączenia
sieciowego do pracy lokalnej. `desktop/` jest samodzielnym pakietem; potrzebuje
sąsiedniego katalogu `core/`.

## Uruchomienie

Użyj aktualnego stabilnego Rust. Na Windows wybierz toolchain MSVC, Visual
Studio Build Tools z C++ i Windows SDK (w tym `fxc.exe`). Na Linuksie potrzebne
są sterownik graficzny z obsługą Vulkan, Wayland lub X11, fontconfig, xkbcommon,
ALSA oraz portal plików XDG. Listę pakietów dla Ubuntu zawiera
[workflow](../.github/workflows/desktop.yml).

Do obliczeń matematycznych i lokalnego OCR pisma odręcznego kartka korzysta
opcjonalnie z Pythona z pakietem SymPy (`sheet/requirements.txt`). W `nix-shell`
ta zależność jest dostępna od razu. Możesz wskazać interpreter przez
`NOTATNIK_SHEET_PYTHON`.

W katalogu `desktop/`:

```sh
cargo check --locked --all-targets -j 2
cargo run --locked --release -j 2
```

Wydanie z CI zawiera edytor kartki w podkatalogu `sheet/`. Rozpakuj całe archiwum i uruchom `sputnik-desktop` (Linux) lub
`sputnik-desktop.exe` (Windows). Dane lokalne trafiają do katalogu danych
użytkownika: `$XDG_DATA_HOME/notatnik` (domyślnie `~/.local/share/notatnik`)
lub `%LOCALAPPDATA%\Notatnik\data`. Do przenoszenia używaj kopii JSON w
Ustawieniach. Zwykłe notatki w kopii można odczytać bez hasła; sejf pozostaje
zaszyfrowany. Import dodaje oddzielne notatniki i przywraca preferencje.

## Praca z notatkami

- `Ctrl+N` otwiera nową notatkę. `Ctrl+S`, „Gotowe”, „Wróć” lub `Esc` zapisują
  zmiany i wracają do listy. „Odrzuć” pozwala wycofać szkic. Lista jest
  podglądem; można zaznaczać zadania, otwierać zdjęcia i słuchać nagrań.
- `Ctrl+K` na liście otwiera wyszukiwanie. Wybierz zakres, użyj `↑` / `↓`
  i `Enter`, aby przejść do odpowiedniego wiersza. Kliknij datę w pasku
  bocznym, aby zobaczyć wystąpienia z różnych notatników.
- W edytorze używaj paska formatowania lub składni tekstowej, np. `- [ ] Plan`.
  `Ctrl+B` i `Ctrl+I` obejmują zaznaczenie znacznikami. „Podgląd” pokazuje
  sformatowaną treść. Pole obok tytułu służy do wklejania emoji.
- „Data” otwiera wbudowany kalendarz. Wybierz dzień i rytm albo ustaw `−` / `+`
  i jednostkę. „Gotowe” wstawia datę w miejscu kursora. Istniejące daty można
  edytować przyciskami pod tekstem. „Raz” wyłącza powtórzenia, `Esc` anuluje.
- Albumy przyjmują JPEG, PNG, GIF i WebP. Kliknij zdjęcie, aby otworzyć
  galerię z miniaturami, strzałkami i powiększaniem. Głosówkę można nagrać
  z mikrofonu, zatrzymać, odsłuchać i wstawić lub wybrać plik audio. Ikona
  transkrypcji na karcie głosówki pokazuje tekst rozpoznany lokalnie przez
  Whisper Small — na systemach z `mlx-omarchy` działa bezpośrednio na MLX GPU
  (`mlx-community/whisper-small-mlx-8bit`, ~282 MB) z automatycznym fallbackiem
  na `whisper-cli` (`ggml-small-q5_1.bin`, ~181 MB; opcjonalnie
  `NOTATNIK_WHISPER_BACKEND=mlx|whisper-cpp`). Gotowe transkrypcje są
  zapisywane przy nagraniu i przeszukiwane z `Ctrl+K`.
- Przycisk **PDF** w edytorze dołącza dokumenty PDF (do limitu 24 MiB na
  notatnik) z automatyczną ekstrakcją tekstu ze stron i wbudowaną przeglądarką
  PDF (pasek miniatur, powiększanie `Ctrl++`/`Ctrl+-`, wyszukiwanie `Ctrl+F`,
  podgląd wyodrębnionego tekstu i zapis kopii).
- **Magiczny ołówek (GLM-OCR)** na Kartce również automatycznie korzysta z
  `mlx-omarchy` na GPU (`mlx-community/GLM-OCR-4bit`, ~1,2 GB) z pełnym
  fallbackiem na wbudowany `llama-server` (`NOTATNIK_OCR_BACKEND=mlx|llama`).
- Edytor automatycznie poprawia wybrane polskie literówki po wpisaniu spacji
  lub interpunkcji. Oczywiste znaki przestankowe koryguje też po krótkiej pauzie.
  Następny Backspace przywraca poprzedni zapis. Kliknięcie
  podkreślenia pokazuje korektę lub synonimy odmienione do zdania.
- Bielik 1.5B pobiera się przy edycji polskiego tekstu. Na komputerze
  z `mlx-omarchy` domyślnie działa wariant MLX 4-bit (~1,13 GB). Wariant
  Q4_K_M (~973 MB) działa przez llama.cpp, gdy runtime MLX nie jest dostępny.
  Przyciskiem × w prawym dolnym rogu można wstrzymać pobieranie. Po załadowaniu
  modelu pojawia się okrągły przycisk. Kliknięcie wyłącza Bielika do końca
  sesji. Model zwalnia pamięć po bezczynności.
  W dłuższym polskim dyktowaniu gotowe korekty mogą trafić do wyniku Whispera
  przy wstawianiu tekstu. Dane słownikowe działają również offline.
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

- Rozpoznany tekst zastępuje zakreślone kreski odręcznym krojem pisma
  (`Kalam`), a rozpoznane wzory trafiają do silnika SymPy razem ze zmiennymi
  zdefiniowanymi wyżej na kartce (`R = 4 kΩ`, potem odręczne `U = I·R`).
- Polski tekst przechodzi lokalną korektę typowych pomyłek liter i znaków
  diakrytycznych na podstawie [listy słów KWJP100](sheet/ocr_data/README.md).
  Gdy aplikacja nie może odczytać wzoru, zachowuje odręczne kreski.
- `Esc` przerywa aktywne rozpoznawanie bez zmian w piśmie. Jedno `Ctrl+Z`
  (albo **Cofnij** w powiadomieniu) przywraca wszystkie zakreślone kreski.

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
   zostanie pobrany przez bezpośrednie szyfrowane połączenie. Obie aplikacje
   muszą działać w czasie wymiany. W razie problemu sprawdź adres, łączność
   i zezwolenie zapory dla wybranego portu wyłącznie w zaufanej sieci.
5. „Synchronizuj” na drugim urządzeniu pobiera i wysyła zmiany. U wystawcy
   ponawia nasłuch. Aplikacja kolejno synchronizuje połączone notatniki podczas
   pracy na liście i odświeża dane lokalne co 15 sekund bez zastępowania
   otwartego szkicu. „Odłącz” zachowuje lokalną kopię. U wystawcy unieważnia
   oba kody, ale nie usuwa wcześniej przekazanych kopii.
