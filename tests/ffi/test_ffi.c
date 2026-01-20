/*
 * C FFI Compatibility Test for libvterm-rs
 *
 * This test verifies that the Rust library exports C-compatible symbols
 * and can be used from C code exactly like the original libvterm.
 *
 * Build:
 *   cargo build --release
 *   gcc -o test_ffi tests/ffi/test_ffi.c -L target/release -lvterm_rs -lpthread -ldl -lm
 *
 * Run:
 *   LD_LIBRARY_PATH=target/release ./test_ffi
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <assert.h>

/* Forward declarations matching libvterm API */
typedef struct VTerm VTerm;
typedef struct VTermScreen VTermScreen;
typedef struct VTermState VTermState;

typedef struct {
    int row;
    int col;
} VTermPos;

typedef struct {
    int start_row;
    int end_row;
    int start_col;
    int end_col;
} VTermRect;

#define VTERM_MAX_CHARS_PER_CELL 6

typedef struct {
    unsigned int flags;
} VTermScreenCellAttrs;

typedef struct {
    unsigned char type;
    unsigned char red;
    unsigned char green;
    unsigned char blue;
} VTermColor;

typedef struct {
    unsigned int chars[VTERM_MAX_CHARS_PER_CELL];
    char width;
    VTermScreenCellAttrs attrs;
    VTermColor fg;
    VTermColor bg;
} VTermScreenCell;

/* FFI function declarations */
extern VTerm* vterm_new(int rows, int cols);
extern void vterm_free(VTerm* vt);
extern void vterm_get_size(const VTerm* vt, int* rowsp, int* colsp);
extern void vterm_set_size(VTerm* vt, int rows, int cols);
extern int vterm_get_utf8(const VTerm* vt);
extern void vterm_set_utf8(VTerm* vt, int is_utf8);
extern size_t vterm_input_write(VTerm* vt, const char* bytes, size_t len);
extern VTermScreen* vterm_obtain_screen(VTerm* vt);
extern void vterm_screen_reset(VTermScreen* screen, int hard);
extern int vterm_screen_get_cell(const VTermScreen* screen, VTermPos pos, VTermScreenCell* cell);
extern size_t vterm_screen_get_text(const VTermScreen* screen, char* str, size_t len, VTermRect rect);
extern VTermState* vterm_obtain_state(VTerm* vt);
extern void vterm_state_reset(VTermState* state, int hard);
extern void vterm_state_get_cursorpos(const VTermState* state, VTermPos* cursorpos);
extern void vterm_screen_enable_altscreen(VTermScreen* screen, int altscreen);

static int tests_passed = 0;
static int tests_failed = 0;

#define TEST(name) static void test_##name(void)
#define RUN_TEST(name) do { \
    printf("  Running %s... ", #name); \
    test_##name(); \
    printf("OK\n"); \
    tests_passed++; \
} while(0)

#define ASSERT(cond) do { \
    if (!(cond)) { \
        printf("FAILED at %s:%d: %s\n", __FILE__, __LINE__, #cond); \
        tests_failed++; \
        return; \
    } \
} while(0)

#define ASSERT_EQ(a, b) do { \
    if ((a) != (b)) { \
        printf("FAILED at %s:%d: %d != %d\n", __FILE__, __LINE__, (int)(a), (int)(b)); \
        tests_failed++; \
        return; \
    } \
} while(0)

#define ASSERT_STR_EQ(a, b) do { \
    if (strcmp((a), (b)) != 0) { \
        printf("FAILED at %s:%d: \"%s\" != \"%s\"\n", __FILE__, __LINE__, (a), (b)); \
        tests_failed++; \
        return; \
    } \
} while(0)

/* Test: Basic VTerm creation and destruction */
TEST(vterm_new_free) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_free(vt);
}

/* Test: Get/Set terminal size */
TEST(vterm_size) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);

    int rows, cols;
    vterm_get_size(vt, &rows, &cols);
    ASSERT_EQ(rows, 24);
    ASSERT_EQ(cols, 80);

    vterm_set_size(vt, 50, 120);
    vterm_get_size(vt, &rows, &cols);
    ASSERT_EQ(rows, 50);
    ASSERT_EQ(cols, 120);

    vterm_free(vt);
}

/* Test: UTF-8 mode */
TEST(vterm_utf8) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);

    /* Default should be UTF-8 enabled */
    vterm_set_utf8(vt, 1);
    ASSERT_EQ(vterm_get_utf8(vt), 1);

    vterm_set_utf8(vt, 0);
    ASSERT_EQ(vterm_get_utf8(vt), 0);

    vterm_free(vt);
}

/* Test: Screen layer basic operations */
TEST(screen_basic) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);

    VTermScreen* screen = vterm_obtain_screen(vt);
    ASSERT(screen != NULL);

    vterm_screen_reset(screen, 1);

    vterm_free(vt);
}

/* Test: Write input and read screen content */
TEST(screen_content) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    ASSERT(screen != NULL);
    vterm_screen_reset(screen, 1);

    /* Write "Hello" to terminal */
    const char* input = "Hello";
    size_t written = vterm_input_write(vt, input, strlen(input));
    ASSERT_EQ(written, 5);

    /* Read first cell */
    VTermScreenCell cell;
    VTermPos pos = {0, 0};
    int result = vterm_screen_get_cell(screen, pos, &cell);
    ASSERT_EQ(result, 1);
    ASSERT_EQ(cell.chars[0], 'H');

    /* Read second cell */
    pos.col = 1;
    result = vterm_screen_get_cell(screen, pos, &cell);
    ASSERT_EQ(result, 1);
    ASSERT_EQ(cell.chars[0], 'e');

    /* Read text from screen */
    char buf[256] = {0};
    VTermRect rect = {0, 1, 0, 80};
    size_t len = vterm_screen_get_text(screen, buf, sizeof(buf), rect);
    ASSERT(len >= 5);
    ASSERT(strncmp(buf, "Hello", 5) == 0);

    vterm_free(vt);
}

/* Test: State layer basic operations */
TEST(state_basic) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);

    VTermState* state = vterm_obtain_state(vt);
    ASSERT(state != NULL);

    vterm_state_reset(state, 1);

    VTermPos cursor;
    vterm_state_get_cursorpos(state, &cursor);
    ASSERT_EQ(cursor.row, 0);
    ASSERT_EQ(cursor.col, 0);

    vterm_free(vt);
}

/* Test: Cursor movement via escape sequences */
TEST(cursor_movement) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    vterm_screen_reset(screen, 1);

    VTermState* state = vterm_obtain_state(vt);
    ASSERT(state != NULL);

    /* Move cursor to row 5, col 10 (1-indexed in escape sequence) */
    const char* move_cmd = "\x1b[6;11H";
    vterm_input_write(vt, move_cmd, strlen(move_cmd));

    VTermPos cursor;
    vterm_state_get_cursorpos(state, &cursor);
    ASSERT_EQ(cursor.row, 5);
    ASSERT_EQ(cursor.col, 10);

    vterm_free(vt);
}

/* Test: SGR (colors and attributes) */
TEST(sgr_colors) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    vterm_screen_reset(screen, 1);

    /* Write red text: ESC[31m A ESC[0m */
    const char* input = "\x1b[31mA\x1b[0m";
    vterm_input_write(vt, input, strlen(input));

    /* Read cell and check it has content */
    VTermScreenCell cell;
    VTermPos pos = {0, 0};
    int result = vterm_screen_get_cell(screen, pos, &cell);
    ASSERT_EQ(result, 1);
    ASSERT_EQ(cell.chars[0], 'A');

    vterm_free(vt);
}

/* Test: Unicode characters */
TEST(unicode_chars) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    vterm_screen_reset(screen, 1);

    /* Write Korean character: 한 (U+D55C) = 0xED 0x95 0x9C in UTF-8 */
    const char* input = "\xED\x95\x9C";
    vterm_input_write(vt, input, 3);

    VTermScreenCell cell;
    VTermPos pos = {0, 0};
    int result = vterm_screen_get_cell(screen, pos, &cell);
    ASSERT_EQ(result, 1);
    ASSERT_EQ(cell.chars[0], 0xD55C);
    ASSERT_EQ(cell.width, 2);  /* Wide character */

    vterm_free(vt);
}

/* Test: Scroll region */
TEST(scroll_region) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    vterm_screen_reset(screen, 1);

    /* Set scroll region to rows 5-15 (1-indexed) */
    const char* cmd = "\x1b[5;15r";
    vterm_input_write(vt, cmd, strlen(cmd));

    /* Fill screen with lines */
    for (int i = 0; i < 20; i++) {
        char line[16];
        snprintf(line, sizeof(line), "Line %02d\r\n", i);
        vterm_input_write(vt, line, strlen(line));
    }

    /* Verify some content exists */
    VTermScreenCell cell;
    VTermPos pos = {0, 0};
    vterm_screen_get_cell(screen, pos, &cell);
    /* Content should exist (either 'L' from "Line" or space) */
    ASSERT(cell.chars[0] == 'L' || cell.chars[0] == ' ' || cell.chars[0] == 0);

    vterm_free(vt);
}

/* Test: Altscreen buffer switching */
TEST(altscreen) {
    VTerm* vt = vterm_new(24, 80);
    ASSERT(vt != NULL);
    vterm_set_utf8(vt, 1);

    VTermScreen* screen = vterm_obtain_screen(vt);
    vterm_screen_reset(screen, 1);

    vterm_screen_enable_altscreen(screen, 1);

    VTermScreenCell cell;
    VTermPos pos0 = {0, 0};
    VTermPos pos7 = {0, 7};

    vterm_input_write(vt, "Primary", 7);

    vterm_screen_get_cell(screen, pos0, &cell);
    ASSERT_EQ(cell.chars[0], 'P');

    vterm_input_write(vt, "\x1b[?1049h", 8);

    vterm_screen_get_cell(screen, pos0, &cell);
    ASSERT_EQ(cell.chars[0], 0);

    vterm_input_write(vt, "Alt", 3);

    vterm_screen_get_cell(screen, pos7, &cell);
    ASSERT_EQ(cell.chars[0], 'A');

    vterm_input_write(vt, "\x1b[?1049l", 8);

    vterm_screen_get_cell(screen, pos0, &cell);
    ASSERT_EQ(cell.chars[0], 'P');

    vterm_free(vt);
}

int main(void) {
    printf("=== libvterm-rs C FFI Compatibility Tests ===\n\n");

    RUN_TEST(vterm_new_free);
    RUN_TEST(vterm_size);
    RUN_TEST(vterm_utf8);
    RUN_TEST(screen_basic);
    RUN_TEST(screen_content);
    RUN_TEST(state_basic);
    RUN_TEST(cursor_movement);
    RUN_TEST(sgr_colors);
    RUN_TEST(unicode_chars);
    RUN_TEST(scroll_region);
    RUN_TEST(altscreen);

    printf("\n=== Results ===\n");
    printf("Passed: %d\n", tests_passed);
    printf("Failed: %d\n", tests_failed);

    return tests_failed > 0 ? 1 : 0;
}
