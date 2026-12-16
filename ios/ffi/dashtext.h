#ifndef DASHTEXT_H
#define DASHTEXT_H
char * _Nullable dashtext_request(const char * _Nonnull path, const char * _Nonnull input);
void dashtext_free(char * _Nullable reply);
#include <stdbool.h>
bool dashtext_sync_available(void);
void dashtext_begin_sync(void);
void dashtext_interrupt(void);
#endif
