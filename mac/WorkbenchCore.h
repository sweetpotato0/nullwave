#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Value ABI shared with src/transcript.rs. Zero-initialize for a new transcript.
typedef struct {
    uint64_t total;
    uint64_t last_quarters;
} NWTokenEstimate;

// UTF-8 bytes are borrowed for this call only. A continuation extends the last
// message, preserving fractions. Other calls start a separately rounded message.
NWTokenEstimate nw_token_estimate(NWTokenEstimate estimate, const uint8_t *data,
                                  size_t len, bool continuation);

// Zero-initialize per PTY launch. Pass the returned value unchanged to the
// next read so split escape sequences and UTF-8 scalars survive packet boundaries.
typedef struct {
    uint64_t quarters;
    uint8_t escape;
    uint8_t pending_len;
    uint8_t pending[3];
} NWTerminalEstimate;

// Borrows at most one 32 KiB PTY read. Larger inputs leave the state unchanged.
NWTerminalEstimate nw_terminal_estimate(NWTerminalEstimate estimate,
                                        const uint8_t *data, size_t len);

// See src/markdown.rs. Each synchronous callback borrows a list of UTF-8 byte
// slices. Text is first, followed by a list marker or code language if present.
// Detail is the heading level or list indentation. A table emits alignments
// (L/C/R), then rows of cells. Each row's detail gives its normalized width.
typedef enum {
    NWBlockText, NWBlockHeading, NWBlockList, NWBlockQuote, NWBlockSeparator,
    NWBlockSpacing, NWBlockCode, NWBlockTable, NWBlockRow
} NWBlockKind;

typedef struct {
    const uint8_t *data;
    size_t len;
} NWMarkdownField;

typedef struct {
    size_t restart_byte;
    size_t stable_blocks;
} NWMarkdownCheckpoint;

typedef void (*NWMarkdownEmit)(void *context, NWBlockKind kind, size_t detail,
                               const NWMarkdownField *fields, size_t count);

// Checkpoint offsets and counts are relative to the supplied suffix.
NWMarkdownCheckpoint nw_markdown_parse(const uint8_t *data, size_t len,
                                        bool has_prefix, void *context, NWMarkdownEmit emit);

// A sidebar or live session owns a scanner. Release after the last call. One bounded UTF-8
// JSON request and one synchronous borrowed JSON reply (16 MiB maximum each).
// On failure the optional reply is a UTF-8 diagnostic of up to 64 KiB.
// Paths are absolute strings, never shell-quoted. Scan and liveDirectories
// maintain separate state. Terminal lookup operations never need a scanner.
void *nw_scanner_create(void);
void nw_scanner_free(void *scanner);
bool nw_project_query(void *scanner, const uint8_t *data, size_t len, bool (*cancelled)(void),
                      void *context, void (*receive)(void *, const uint8_t *, size_t));

typedef struct { size_t added, removed, hunks; bool partial; } NWDiffCounts;
// Borrow the displayed UTF-8 patch, without constructing line strings.
NWDiffCounts nw_diff_counts(const uint8_t *data, size_t len);

// The window owns this main-actor-only index. Workspace keys are object
// identities, and slot UUIDs are the 16 bytes of Foundation's uuid_t.
typedef struct NWSessionIndex NWSessionIndex;
typedef struct {
    uint8_t id[16];
    uint64_t run;
    bool running, attention, failed, completed, visible;
} NWSessionSlot;
typedef struct { size_t total, running, attention, failed, unread; } NWSessionCounts;
NWSessionIndex *nw_sessions_create(void);
void nw_sessions_free(NWSessionIndex *index);
void nw_sessions_replace(NWSessionIndex *index, uintptr_t key, const NWSessionSlot *slots, size_t count);
NWSessionCounts nw_sessions_counts(const NWSessionIndex *index);
bool nw_sessions_unread(NWSessionIndex *index, uintptr_t key, const uint8_t (*id)[16], bool clear);

// One handle per work row. Submit newest first, then consume the handle
// exactly once via nw_work_finish. active is the one-based message index.
typedef struct NWWork NWWork;
typedef enum {
    NWTool, NWRead, NWSearch, NWList, NWRun, NWAdded, NWModified, NWDeleted,
    NWRenamed, NWMixed, NWImage, NWWeb, NWAgent, NWCompact
} NWWorkKind;
typedef struct {
    size_t active, tools, reads, searches, lists, runs, changes[5], images, web, agents, compact;
    bool failed, interrupted;
} NWWorkSummary;
NWWork *nw_work_create(void);
NWWorkSummary nw_work_finish(NWWork *work);
// True exactly once for the newest running activity, if present.
bool nw_work_message(NWWork *work, size_t index, bool running, bool failed, bool interrupted);
bool nw_work_target(NWWork *work, const uint8_t *turn, size_t len, const uint8_t *id, size_t size);
void nw_work_add(NWWork *work, NWWorkKind kind, const uint8_t *name, size_t len, size_t count);
bool nw_agent_active(const uint8_t *data, size_t len);
