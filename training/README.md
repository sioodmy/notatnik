# Sputnik Training

Dwa modele do pracy z polskim tekstem. Trening działa lokalnie i sam pobiera
bazę GLM-OCR, polski korpus oraz fonty. Wystarczy Windows x64, aktualny
sterownik NVIDIA i około 12 GB wolnego miejsca. Domyślna konfiguracja celuje
w RTX 4060 z 8 GB VRAM.

## Uruchomienie na Windowsie

Wklej jedną linię do PowerShella. Skrypt instaluje zarządzanego Pythona 3.12
i PyTorch z CUDA w katalogu użytkownika. Nie wymaga konta na Hugging Face,
Gita, WSL, administratora ani osobnego CUDA Toolkit.

```powershell
$ref='v1.1.0'; $f=Join-Path $env:TEMP "sputnik-$ref.ps1"; Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/sioodmy/sputnik-training/$ref/run.ps1" -OutFile $f -ErrorAction Stop; powershell.exe -NoProfile -ExecutionPolicy Bypass -File $f -Ref $ref
```

Skrypt uruchamia najpierw GRU, potem GLM-OCR. Powtórzenie komendy wznawia
trening od ostatniego zapisu i pomija ukończone etapy. Końcówkę polecenia
można uzupełnić o:

- `-Profile smoke` do sprawdzenia instalacji, treningu i zapisu obu modeli
  po kilku krokach. Nadal pobiera rzeczywiste dane i wagi bazowe.
- `-Stage gru` lub `-Stage ocr` do odpalenia tylko jednego modelu.
- `-LowVram` do OCR z mniejszymi obrazami. Po błędzie braku VRAM skrypt
  automatycznie próbuje tego profilu.
- `-Root 'D:\SputnikTraining'` do zapisania kodu, danych, pakietów i modeli
  na innym dysku.

## Pliki po treningu

Wyniki znajdziesz w `%LOCALAPPDATA%\SputnikTraining\output\full`.
Profil testowy zapisuje do `output\smoke`.

| Katalog | Zawartość |
| --- | --- |
| `gru` | `context-gru-pl.safetensors` (ok. 0,35 MB), `lexicon.json`, filtr poprawnych form `valid-forms.gz` i wyniki testów literówek w `metrics.json` |
| `ocr-math` (lub `ocr-math-low-vram`) | adapter `glm-ocr-pl-lora`, transkrypcje w `predictions.json` oraz osobne wyniki dla tekstu i wzorów w `metrics.json` |

GLM-OCR używa LoRA r=8 na projekcjach uwagi dekodera, bazowych wag BF16 i jednej
próbki w pamięci na raz. Trening pełnego profilu obejmuje 1200 kroków
optymalizatora z akumulacją po cztery próbki. Plik adaptera służy do użycia
z przypiętą wersją GLM-OCR przez Transformers i PEFT. Do uruchomienia go
w obecnym runtime GGUF aplikacji Sputnik potrzebna jest osobna konwersja.

ContextGRU-LM uczy się przewidywać litery słowa na podstawie sąsiednich słów
z lewej i prawej strony. SymSpell i indeks znaków bez ogonków dostarczają
kandydatów, a GRU ocenia ich dopasowanie i może wstrzymać sugestię. Kilka
często mylonych par obejmuje też zamianę poprawnego słownikowo słowa,
np. „może” i „morze”. Wyniki testu obejmują sztuczne literówki, zmiany
w poprawnych słowach i przykłady takich par.

Oba modele dostają przykłady techniczne po polsku, m.in. z elektroniki,
matematyki, informatyki, mechaniki i automatyki. GLM-OCR ćwiczy również
krótkie zapisy pomiarów, np. „220 µF” i „4,7 kΩ”. Raport OCR podaje
osobne wyniki dla próbki technicznej, a raport GRU sprawdza poprawki
literówek technicznych i wskazuje zbędne zmiany w poprawnych notatkach.

W trybie rozpoznawania wzorów GLM-OCR uczy się zapisywać LaTeX z obrazów.
Około 45% próbek OCR to wzory, z czego większość stanowią macierze. Zbiór
obejmuje macierze prostokątne, ujemne liczby, ułamki, indeksy, nawiasy
kwadratowe i okrągłe, wyznaczniki i macierze rozszerzone. Wzory z analizy
to m.in. granice, pochodne, całki, szeregi i równania różniczkowe.
Przykłady wzorów do ewaluacji mają rozłączne etykiety z przykładami
treningowymi, a raport mierzy zgodność LaTeX oraz osobno wymiary, rodzaj
nawiasu lub separatora i treść komórek macierzy. Metryki porównują zapis
po normalizacji typografii, bez sprawdzania równoważności matematycznej.

## Test własnego obrazu lub tekstu

Po treningu uruchom w PowerShellu, zmieniając ścieżkę do obrazu. Przykład
zakłada domyślną lokalizację i profil `full`.

```powershell
$root = Join-Path $env:LOCALAPPDATA 'SputnikTraining'
$env:HF_HOME = Join-Path $root 'hf-cache'
$env:PYTHONUTF8 = '1'
$src = (Get-ChildItem $root -Directory -Filter 'source-*' | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
$venv = (Get-ChildItem $root -Directory -Filter 'venv-*' | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
$py = Join-Path $venv 'Scripts\python.exe'
& $py (Join-Path $src 'gru.py') --model (Join-Path $root 'output\full\gru') 'wpisz tekst z litrewką'
$adapter = Join-Path $root 'output\full\ocr-math\glm-ocr-pl-lora'
& $py (Join-Path $src 'ocr.py') --adapter $adapter 'C:\skany\notatka.jpg'
& $py (Join-Path $src 'ocr.py') --adapter $adapter --formula 'C:\skany\macierz.jpg'
```

Dla profilu z mniejszymi obrazami użyj ścieżki z `ocr-math-low-vram`. Tryb
`ocr.py --device cpu` umożliwia sprawdzenie adaptera również na CPU.

## Dane i pomiar jakości

- Tekst pochodzi z [polskiego wycinka Wikipedii Wikimedia](https://huggingface.co/datasets/wikimedia/wikipedia/tree/3e1f92c331f318af862b87e2319ed5dc26d80f5d/20231101.pl)
  (CC BY-SA 3.0 / GFDL według karty zbioru). Skrypt pobiera jeden plik
  Parquet (231 MB), odkłada artykuły do rozłącznych zbiorów, usuwa powtórzone
  fragmenty i zapisuje adres artykułu przy każdym fragmencie w lokalnym JSONL.
  Artykuły techniczne wybiera na podstawie tytułu. Dodatkowe polskie
  przykłady w stylu krótkich notatek z zajęć są w `technical.py`.
- Obrazy OCR powstają z tych fragmentów. Obejmują druk i fonty imitujące
  pismo odręczne, z lekką rotacją, rozmyciem, kompresją i liniami zeszytu.
  Fonty i ich pliki OFL pochodzą z [Google Fonts](https://github.com/google/fonts/tree/99c71a05dd6b9e1224bd42d3ecef52ad91f72f65/ofl).
- Filtr poprawnych form i odmiany terminów technicznych powstają z
  [listy odmian SJP.PL](https://sjp.pl/sl/odmiany/) z 4 grudnia 2026,
  użytej na licencji CC BY 4.0. Informacja źródłowa trafia do
  `gru/SJP-README.txt`.
- Bazowy model OCR to [zai-org/GLM-OCR](https://huggingface.co/zai-org/GLM-OCR/tree/ca5d8b3e287e52589e37c28385d9655ee4372f9d)
  na licencji MIT. Ewaluacja porównuje bazę i LoRA na tych samych obrazach
  z odłożonych artykułów. Niższe CER i WER oznaczają mniej błędów znaków i słów.
  Wynik dotyczy obrazów syntetycznych. Jakość na rzeczywistym piśmie odręcznym
  wymaga sprawdzenia na zdjęciach notatek.
