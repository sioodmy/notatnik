# Dane polskiej korekty

- Fleksja i rozpoznawanie form pochodzą z danych Morfeusza 2 / SGJP
  `pl.sgjp.sgjp-2026.12.14` ([źródło](https://download.sgjp.pl/morfeusz/current/), [licencja](SGJP-LICENSE.txt)).
- Grupy synonimów i glosy pochodzą ze Słowosieci 5.0 (Politechnika Wrocławska),
  z eksportu WN-LMF z 28.10.2026 ([źródło](https://hdl.handle.net/11321/1019),
  [licencja](plWordNet-LICENSE.txt)).
- Ranking i autokorekta używają liczby wystąpień form z KWJP100
  (Instytut Podstaw Informatyki PAN, CC BY 4.0).
  [Źródłowa lista KWJP100](https://github.com/ipipan/kwjp100-varia/blob/a235dcf9fae6c87f854faafe76d32f2e66f3f690/freqlists/kwjp100-slowa-orth_lc-all.csv.gz) · [Korpus](https://kwjp.pl/overview).

Tabele zawierają wybrane jednowyrazowe hasła oraz ich formy. Generuje je
`python3 desktop/scripts/proofreading-data.py SGJP.tsv.gz Słowosieć.xml.gz desktop/assets/proofreading/kwjp-words.tsv.gz`.

Katalog `context-gru` zawiera wytrenowane wagi ContextGRU-LM,
słownik kandydatów i filtr poprawnych form. Model pochodzi z treningu
[Sputnik Training v1.1.0](https://github.com/sioodmy/sputnik-training/tree/v1.1.0).
Filtr i odmiany terminów technicznych korzystają z listy odmian SJP.PL
z 4 grudnia 2026 na licencji CC BY 4.0. [Źródło](https://sjp.pl/sl/odmiany/) · [Informacja o licencji](SJP-LICENSE.txt).
