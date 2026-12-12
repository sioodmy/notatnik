#pragma once
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
  char * _Nullable value;
  bool success;
} NotatnikResult;

NotatnikResult notatnik_execute(const char * _Nonnull directory, const char * _Nonnull command);
void notatnik_free(char * _Nonnull value);

#ifdef __cplusplus
}
#endif
