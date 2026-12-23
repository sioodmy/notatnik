<img src="assets/icon.svg" width="64" height="64" alt="">

# Sputnik

Lokalna aplikacja do notatek na Linux, Windows i macOS (Rust/GPUI) oraz iOS i Android
(React Native). Notatniki można udostępniać bezpośrednio w domowej sieci lub
przez Tailscale. Każde urządzenie ma własną kopię i działa również offline.

## Instalacja na desktopie

Na Linuksie z Nix, z katalogu repozytorium:

```sh
nix run .                 # Uruchamia Sputnika
nix build .               # Buduje paczkę z aplikacją i demonem
nix develop               # Środowisko do pracy nad desktopem
```

Na Windows uruchom `sputnik-desktop-setup.exe` z wydania desktopowego.
Instalator dodaje skrót w menu Start i uruchamia synchronizację w tle
od razu oraz przy każdym logowaniu.

Na macOS 15 lub nowszym otwórz `Sputnik-macos-arm64.dmg` (Apple Silicon)
albo `Sputnik-macos-x86_64.dmg` (Intel) z wydania desktopowego i przeciągnij
Sputnika do folderu Aplikacje.

Wymagania dla pozostałych dystrybucji i Windows oraz skróty klawiaturowe
opisuje [instrukcja desktopowa](desktop/README.md). Telefon wymaga kompilacji
z natywnym modułem Rust. [Instrukcja mobilna](docs/mobile-build.md) opisuje
budowanie, instalację i podpisywanie.

## Kanały RSS

Wklej adres kanału RSS, Atom lub JSON Feed w notatce — aplikacja sprawdzi go
i zamieni w rozwiniętą kartę z najnowszymi pozycjami. Kliknięcie artykułu
otwiera pełnoekranowy czytnik z oczyszczoną treścią i zdjęciami; jeśli kanał
zawiera tylko zajawkę, treść jest pobierana i wyodrębniana ze strony artykułu.
Odświeżanie i otwieranie oryginału są dostępne z karty oraz czytnika. Kanały
działają bezpośrednio z urządzenia, bez serwera pośredniczącego; treść
pobranych kanałów i artykułów jest buforowana lokalnie i nie trafia do
notatek, synchronizacji ani kopii zapasowych.

## Synchronizacja

Przy dodawaniu zdjęć aplikacja zmniejsza duże fotografie JPEG do 2048 px
na dłuższym boku. Albumy mogą zawierać małe miniatury do przewijania.
Nowe głosówki są nagrywane w mono przy 48 kb/s (AAC w M4A na telefonie,
MP3 na desktopie). Minuta głosu zajmuje około 360 kB przed zapisem
w zaszyfrowanej bibliotece.

W otwartej, wcześniej zapisanej notatce we współdzielonym notatniku działa
autozapis. Gdy oba urządzenia mają otwarty edytor i połączenie z gospodarzem,
zmiany pojawiają się po kilku sekundach. Rozłączne zmiany tekstu i pól scalają
się automatycznie. Przy nakładających się zmianach wybierz **Porównaj wersje**
na karcie notatki. Możesz zachować oryginał albo równoległą edycję.

1. Na pierwszym urządzeniu otwórz notatnik i wybierz udostępnianie. Wybierz
   adres interfejsu LAN lub Tailscale i włącz nasłuch.
2. Utwórz zaproszenie z prawem odczytu albo edycji. Na drugim urządzeniu
   wybierz **Dołącz z kodem** i wklej zaproszenie.
3. Na desktopie synchronizacja działa także po zamknięciu okna. Telefon
   synchronizuje, gdy aplikacja jest otwarta. Możesz również wybrać
   **Synchronizuj**. Przy sprzecznych edycjach zachowają się obie wersje.
   Odłączenie u wystawcy unieważnia kody tego notatnika.

Zaproszenie zawiera klucz dostępu do jednego notatnika. Hasło do prywatnych
notatek podajesz osobno. Połączenie TCP między aplikacjami jest szyfrowane
protokołem Noise. Przy połączeniu przez adres LAN synchronizacja działa także
po odłączeniu internetu. Dla adresu Tailscale trasę wybiera klient VPN, który
może użyć przekaźnika DERP. Typ połączenia pokazuje `tailscale status`.
[Opis połączeń Tailscale](https://tailscale.com/docs/reference/connection-types)

## Dane i kopie

Kłódka notatnika otwiera sejf chroniony hasłem lub PIN-em. Po zablokowaniu
prywatne notatki znikają również z kalendarza i wyników wyszukiwania. Na
obsługiwanych telefonach można powiązać odblokowanie z biometrią.

Eksport JSON w ustawieniach zawiera treść zwykłych notatek, załączniki oraz
zaszyfrowane prywatne notatki. Import dodaje osobne notatniki. Zaproszenia
i klucze urządzenia pozostają lokalne. Limit załączników wynosi 24 MiB na
notatnik. Kompresja po okresie bezczynności jest bezstratna. Oszczędność zależy
od formatu zdjęcia lub nagrania.

## Budowanie w GitHub Actions

[Desktop](.github/workflows/desktop.yml) buduje aplikację dla Linux i Windows.
[Mobile](.github/workflows/mobile.yml) przygotowuje APK, aplikację dla symulatora
i archiwum dla fizycznego iPhone’a. [Rust core](.github/workflows/core.yml)
sprawdza zapis, szyfrowanie i protokół P2P. Po udanym przebiegu paczki można
pobrać z sekcji **Artifacts**.

Sputnik zachowuje identyfikatory instalacji, katalogi danych i formaty plików
wcześniejszego Notatnika, dzięki czemu aktualizacja korzysta z istniejących notatek.
