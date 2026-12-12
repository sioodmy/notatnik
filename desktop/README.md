# Notatnik — Linux i Windows

Natywna aplikacja Rust/GPUI. Nie wymaga przeglądarki, konta ani połączenia
sieciowego do pracy lokalnej. `desktop/` jest samodzielnym pakietem; potrzebuje
sąsiedniego katalogu `core/`.

## Uruchomienie

Użyj aktualnego stabilnego Rust. Na Windows wybierz toolchain MSVC, Visual
Studio Build Tools z C++ i Windows SDK (w tym `fxc.exe`). Na Linuksie potrzebne
są sterownik graficzny z obsługą Vulkan, Wayland lub X11, fontconfig, xkbcommon,
ALSA oraz portal plików XDG. Listę pakietów dla Ubuntu zawiera
[workflow](../.github/workflows/desktop.yml).

W katalogu `desktop/`:

```sh
cargo check --locked --all-targets -j 2
cargo run --locked --release -j 2
```

Wydanie z CI: rozpakuj archiwum i uruchom `notatnik-desktop` (Linux) lub
`notatnik-desktop.exe` (Windows). Dane lokalne trafiają do katalogu danych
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
  z mikrofonu, zatrzymać, odsłuchać i wstawić lub wybrać plik audio. Limit
  multimediów to 24 MiB na notatnik. Dostępność odtwarzania zależy od kodeka
  (np. WebM z Opus nie zagra w dekoderze Rodio). Pliki HEIC z innych urządzeń
  są zachowywane, ale bez podglądu. Ustawienia sterują lokalną, bezstratną
  kompresją nieaktywnych notatek z multimediami.
- Kliknij kłódkę notatnika i ustaw osobne hasło lub 6-cyfrowy PIN. Kłódka
  przy tytule notatki zmienia jej widoczność. Ukrycie notatki, przejście do
  innej aplikacji lub 5 minut bezczynności zamyka sejf. Nie można w ten sposób
  cofnąć treści udostępnionych wcześniej.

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
4. Na drugim urządzeniu wybierz „Dołącz z kodem” i wklej kod. Notatnik
   zostanie pobrany przez bezpośrednie szyfrowane połączenie. Obie aplikacje
   muszą działać w czasie wymiany. W razie problemu sprawdź adres, łączność
   i zezwolenie zapory dla wybranego portu wyłącznie w zaufanej sieci.
5. „Synchronizuj” na drugim urządzeniu pobiera i wysyła zmiany. U wystawcy
   ponawia nasłuch. Aplikacja kolejno synchronizuje połączone notatniki podczas
   pracy na liście i odświeża dane lokalne co 15 sekund bez zastępowania
   otwartego szkicu. „Odłącz” zachowuje lokalną kopię. U wystawcy unieważnia
   oba kody, ale nie usuwa wcześniej przekazanych kopii.
