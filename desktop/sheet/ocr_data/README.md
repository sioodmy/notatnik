# Dane do korekty polskiego OCR

`kwjp-words.tsv.gz` zawiera formy tekstowe i liczby wystąpień z listy frekwencyjnej KWJP100. Zachowano małe litery polskiego alfabetu oraz `q`, `v`, `x` i formy o długości od 2 do 40 liter. Formy bez znaków diakrytycznych mają co najmniej 12 wystąpień. Plik powstał z pierwszych dwóch kolumn źródłowego CSV.

Autor danych to Instytut Podstaw Informatyki PAN. Dane są udostępniane na licencji [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). [Źródłowa lista KWJP100](https://github.com/ipipan/kwjp100-varia/blob/a235dcf9fae6c87f854faafe76d32f2e66f3f690/freqlists/kwjp100-slowa-orth_lc-all.csv.gz) · [Korpus Współczesnego Języka Polskiego](https://kwjp.pl/overview)

## Adapter GLM-OCR

Adapter LoRA r=8, α=16 pochodzi z treningu Sputnik Training v1.1.0 na polskim
tekście, notatkach technicznych, macierzach i wzorach z analizy matematycznej.
Silnik MLX używa bezpośrednio pliku `glm-ocr-pl-lora.safetensors`.
Warianty GGUF zapisują te same wagi w FP16. W projekcjach Q i K wiersze
macierzy B są permutowane do układu NeoX na 64 lub 128 wymiarach
rotacyjnych, zgodnie z wartością `glm4.rope.dimension_count` modelu bazowego.
[Konfiguracja treningu](https://github.com/sioodmy/sputnik-training/tree/v1.1.0) · [Bazowy GLM-OCR](https://huggingface.co/zai-org/GLM-OCR/tree/ca5d8b3e287e52589e37c28385d9655ee4372f9d).
