#ifndef REVIEW_DESK_H
#define REVIEW_DESK_H

/// Answer a JSON request; see src/bridge.rs. A null db_path uses the default
/// database. Free the result with review_desk_free.
char *review_desk_call(const char *db_path, const char *request);

/// Release a string returned by review_desk_call.
void review_desk_free(char *response);

#endif
