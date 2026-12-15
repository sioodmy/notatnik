"""Original Polish examples in the style of engineering lecture and lab notes."""

TERMS = (
    "rezystancja", "reaktancja", "impedancja", "admitancja", "konduktancja",
    "pojemność elektryczna", "indukcyjność", "częstotliwość rezonansowa",
    "napięcie skuteczne", "prąd zwarciowy", "przesunięcie fazowe", "dzielnik napięcia",
    "kondensator elektrolityczny", "rezystor", "tranzystor MOSFET", "dioda Zenera",
    "wzmacniacz operacyjny", "przetwornik analogowo-cyfrowy", "oscyloskop",
    "charakterystyka amplitudowa", "odpowiedź impulsowa", "transmitancja operatorowa",
    "transformata Laplace’a", "szereg Fouriera", "twierdzenie Thévenina",
    "prawa Kirchhoffa", "metoda potencjałów węzłowych", "mostek Wheatstone’a",
    "rząd macierzy", "wyznacznik", "wartość własna", "wektor własny",
    "iloczyn wektorowy", "pochodna cząstkowa", "gradient", "całka oznaczona",
    "równanie różniczkowe", "warunek brzegowy", "metoda najmniejszych kwadratów",
    "rozkład normalny", "odchylenie standardowe", "niepewność pomiarowa",
    "złożoność obliczeniowa", "przeszukiwanie wszerz", "kolejka priorytetowa",
    "tablica mieszająca", "wyścig wątków", "wzajemne wykluczanie", "arytmetyka zmiennoprzecinkowa",
    "normalizacja bazy danych", "spójność transakcji", "algorytm Dijkstry",
    "moment bezwładności", "moment zginający", "moduł Younga", "naprężenie styczne",
    "odkształcenie względne", "granica plastyczności", "współczynnik tarcia",
    "liczba Reynoldsa", "spadek ciśnienia", "lepkość dynamiczna",
    "współczynnik przewodzenia ciepła", "wymiennik przeciwprądowy", "pojemność cieplna",
    "tolerancja wymiarowa", "chropowatość powierzchni", "gwint metryczny",
    "kinematyka odwrotna", "regulator PID", "uchyb ustalony", "stabilność układu",
)

FRAMES = (
    "Na ćwiczeniach pojawiło się pojęcie: {term}. Przejrzeć przykład z tablicy.",
    "Przed kolokwium powtórzyć temat „{term}” i rozwiązać dwa zadania.",
    "Do sprawozdania o zagadnieniu „{term}” dopisać założenia i jednostki.",
    "W raporcie hasło „{term}” trzeba uzupełnić o wykres i krótki wniosek.",
    "Zagadnienie „{term}” omówiliśmy na wykładzie. Na ćwiczeniach będą obliczenia.",
    "Na kartce pod hasłem „{term}” zapisać wzór, oznaczenia i założenia.",
    "Z rozdziału „{term}” wypisać definicję i sprawdzić, kiedy można jej użyć.",
    "Pojęcie „{term}” wróciło w zadaniu. Sprawdzić wynik z grupą laboratoryjną.",
    "Temat „{term}” powtórzyć przed zajęciami. Wziąć notatki i kalkulator.",
    "Przy zagadnieniu „{term}” dopisać, skąd bierze się zależność na wykresie.",
)

MEASUREMENTS = (
    "Rezystor {a} kΩ połączono szeregowo z rezystorem {b} kΩ.",
    "Oscyloskop pokazuje amplitudę {a} V i okres {b} ms.",
    "Pojemność kondensatora wynosi {a} µF, a indukcyjność cewki {b} mH.",
    "Przy napięciu {a} V zmierzono prąd {b} mA.",
    "Generator ustawiono na {a} kHz. Wzmocnienie wzrosło o {b} dB.",
    "Belkę obciążono siłą {a} kN w odległości {b} cm od podpory.",
    "W próbce obliczyć naprężenie dla siły {a} N i przekroju {b} mm².",
    "Różnica temperatur wynosi {a} °C, a strumień ciepła {b} W.",
    "Dla n = {a} algorytm wykonał {b} porównań. Porównać z O(n log n).",
    "Pomiary: Δt = {a} ms, f = {b} Hz. Sprawdzić niepewność odczytu.",
    "Wynik pomiaru to ({a} ± 0,{b}) V. Zanotować zakres miernika.",
    "Liczba wierszy: {a}. Liczba kolumn: {b}. Obliczyć rząd macierzy.",
)

TECHNICAL_EVAL = (
    "Za pomocą oscyloskopu zmierzono przesunięcie fazowe między prądem i napięciem.",
    "Impedancja zależy od częstotliwości. Przy rezonansie reaktancje się znoszą.",
    "Z praw Kirchhoffa zapisaliśmy równania dla trzech węzłów obwodu.",
    "Kondensator 220 µF ładuje się przez rezystor 4,7 kΩ.",
    "Niepewność pomiarowa wynosi ±0,03 V. Odczyt napięcia to 5,02 V.",
    "Dla częstotliwości 50 Hz obliczyć wartość skuteczną napięcia.",
    "Przed wyznaczeniem wartości własnych obliczyć wielomian charakterystyczny macierzy.",
    "Pochodna cząstkowa względem x jest jedną ze składowych gradientu.",
    "Odchylenie standardowe obliczyć z pięciu niezależnych odczytów.",
    "Kolejka priorytetowa przechowuje wierzchołki w porządku według odległości.",
    "W algorytmie Dijkstry odległość zależy od wag poszczególnych krawędzi.",
    "Sekcja krytyczna zapobiega wyścigowi wątków przy zapisie współdzielonego licznika.",
    "Znaleźć moment bezwładności przekroju względem osi przechodzącej przez środek ciężkości.",
    "Moduł Younga określa związek naprężenia z odkształceniem w zakresie sprężystym.",
    "Przekrój ma pole 14 mm². Obciążenie wynosi 180 N.",
    "Po zwiększeniu prędkości cieczy wzrosła liczba Reynoldsa.",
    "Regulator PID ograniczył uchyb ustalony po zmianie wartości zadanej.",
    "Druga harmoniczna sygnału występuje przy częstotliwości 2 kHz.",
    "Przebieg przetwornika analogowo-cyfrowego porównać z napięciem odniesienia.",
    "W protokole zapisać chropowatość powierzchni i tolerancję wymiarową.",
    "Na wejściu wzmacniacza operacyjnego wystąpiło napięcie 8,3 mV.",
    "Zanotować stałą czasową τ oraz różnicę temperatur ΔT = 23 °C.",
    "Z obliczeń wychodzi R = 47 Ω i P = 0,25 W.",
    "Sprawdzić, czy transformata Laplace’a spełnia podany warunek początkowy.",
)

TECHNICAL_TYPOS = (
    ("impednacja zależy od częstotliwości", "impedancja"),
    ("odczytujemy częstotliwosc z przebiegu", "częstotliwość"),
    ("na stole leży kondensatr elektrolityczny", "kondensator"),
    ("w obwodzie zmierzono rezystnację przewodu", "rezystancję"),
    ("przed pomiarem ustaw oscylokop na 1 ms", "oscyloskop"),
    ("wyznaczyć rząd macirezy układu", "macierzy"),
    ("kolejka priorytetwoa przechowuje wierzchołki", "priorytetowa"),
    ("porównać współczynnki tarcia dla obu próbek", "współczynnik"),
    ("obliczyć moduł odkształcena i zapisać wynik", "odkształcenia"),
    ("czujnik pokazuje napiecie 5 V", "napięcie"),
)


def training_lines():
    notes = [frame.format(term=term) for term in TERMS for frame in FRAMES]
    measurements = [
        frame.format(a=a, b=b)
        for frame in MEASUREMENTS
        for a, b in ((2, 4), (3, 5), (4, 7), (10, 9), (15, 2), (24, 6), (50, 8), (120, 3))
    ]
    return notes + measurements
