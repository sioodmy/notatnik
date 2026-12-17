#pragma once
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
  char * _Nullable value;
  bool success;
} NotatnikResult;

NotatnikResult notatnik_canvas_svg(const char * _Nonnull svg);
NotatnikResult notatnik_execute(const char * _Nonnull directory, const char * _Nonnull command);
NotatnikResult notatnik_parse_feed(const char * _Nonnull base64, const char * _Nonnull url, const char * _Nullable contentType);
NotatnikResult notatnik_extract_article(const char * _Nonnull base64, const char * _Nonnull url, const char * _Nullable contentType);
NotatnikResult notatnik_feed_article(const char * _Nonnull feedJson, const char * _Nonnull itemId);
NotatnikResult notatnik_merge_article(const char * _Nonnull fallbackJson, const char * _Nonnull extractedJson);
void notatnik_free(char * _Nonnull value);

#ifdef __cplusplus
}
#endif
