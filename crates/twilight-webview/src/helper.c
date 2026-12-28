/* WebKitGTK side of the Linux browser host. It owns GTK's main loop and nothing else: every
 * navigation, resource, message and cookie decision is made by the desktop process, which talks to
 * this one over an inherited socket and receives pictures through an inherited memory file.
 *
 * A message is { uint32 payload length, uint8 kind, payload }, little endian, both ways. The kinds
 * are those of handle() below and of decode() in crates/twilight-win32/src/webview_linux.rs. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <gtk/gtk.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <unistd.h>
#include <webkit2/webkit2.h>

enum { SLOTS = 3, MAX_MESSAGE = 96 * 1024 * 1024 };
static int CONTROL, PICTURES; /* inherited descriptors */

/* ---- wire ---- */
typedef struct { uint8_t kind; uint32_t len; uint8_t data[]; } Message;
typedef struct { const uint8_t *at, *end; gboolean bad; } Reader;

static gboolean read_all(void *to, size_t len) {
    uint8_t *p = to;
    while (len) {
        ssize_t n = recv(CONTROL, p, len, 0);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return FALSE;
        p += n; len -= (size_t)n;
    }
    return TRUE;
}
static void write_all(const void *from, size_t len) {
    const uint8_t *p = from;
    while (len) {
        ssize_t n = send(CONTROL, p, len, MSG_NOSIGNAL);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) _exit(0); /* the desktop is gone */
        p += n; len -= (size_t)n;
    }
}
static void send_message(uint8_t kind, GByteArray *body) {
    uint8_t head[5];
    uint32_t len = body ? body->len : 0;
    memcpy(head, &len, 4); head[4] = kind;
    write_all(head, 5);
    if (body) { write_all(body->data, body->len); g_byte_array_unref(body); }
}
static void put(GByteArray *b, const void *p, size_t n) { g_byte_array_append(b, p, (guint)n); }
static void put_u32(GByteArray *b, uint32_t v) { put(b, &v, 4); }
static void put_u8(GByteArray *b, uint8_t v) { put(b, &v, 1); }
static void put_text(GByteArray *b, const char *s) {
    uint32_t n = s ? (uint32_t)strlen(s) : 0;
    put_u32(b, n); if (n) put(b, s, n);
}
static void send_text(uint8_t kind, const char *s) {
    GByteArray *b = g_byte_array_new(); put_text(b, s); send_message(kind, b);
}
static void take(Reader *r, void *to, size_t n) {
    if (r->bad || (size_t)(r->end - r->at) < n) { r->bad = TRUE; memset(to, 0, n); return; }
    memcpy(to, r->at, n); r->at += n;
}
static uint32_t get_u32(Reader *r) { uint32_t v; take(r, &v, 4); return v; }
static uint8_t get_u8(Reader *r) { uint8_t v; take(r, &v, 1); return v; }
static double get_f64(Reader *r) { double v; take(r, &v, 8); return v; }
static char *get_text(Reader *r) {
    uint32_t n = get_u32(r);
    if (r->bad || (size_t)(r->end - r->at) < n) { r->bad = TRUE; return g_strdup(""); }
    char *s = g_strndup((const char *)r->at, n); r->at += n; return s;
}

/* ---- state ---- */
static GtkWidget *window, *web;
static WebKitUserContentManager *content;
static WebKitWebContext *context;
static gboolean offscreen, visible = TRUE, dirty, closing;
static uint8_t *shared; static size_t shared_len, slot_len;
static gboolean slot_busy[SLOTS];
static guint capture_timer; static gint64 last_capture; static guint interval_ms = 16;
static int view_w = 1, view_h = 1;
static guint held_buttons;
static uint32_t next_id;
static GHashTable *decisions, *requests; /* id -> object awaiting the desktop's answer */
static WebKitOptionMenu *option_menu;

/* ---- input method: the desktop owns the real one ---- */
typedef struct { WebKitInputMethodContext parent; char *preedit; guint cursor; } DesktopIm;
typedef struct { WebKitInputMethodContextClass parent; } DesktopImClass;
G_DEFINE_TYPE(DesktopIm, desktop_im, WEBKIT_TYPE_INPUT_METHOD_CONTEXT)
static DesktopIm *im;
static void send_ime(gboolean on) { GByteArray *b = g_byte_array_new(); put_u8(b, on); send_message('i', b); }
static void im_focus_in(WebKitInputMethodContext *c) { (void)c; send_ime(TRUE); }
static void im_focus_out(WebKitInputMethodContext *c) { (void)c; send_ime(FALSE); }
static void im_area(WebKitInputMethodContext *c, int x, int y, int w, int h) {
    (void)c; GByteArray *b = g_byte_array_new();
    put_u32(b, (uint32_t)x); put_u32(b, (uint32_t)y); put_u32(b, (uint32_t)w); put_u32(b, (uint32_t)h);
    send_message('c', b);
}
static void im_preedit(WebKitInputMethodContext *c, char **text, GList **underlines, guint *cursor) {
    DesktopIm *self = (DesktopIm *)c;
    if (text) *text = g_strdup(self->preedit ? self->preedit : "");
    if (underlines) *underlines = self->preedit && *self->preedit
        ? g_list_prepend(NULL, webkit_input_method_underline_new(0, (guint)g_utf8_strlen(self->preedit, -1))) : NULL;
    if (cursor) *cursor = self->cursor;
}
static gboolean im_filter(WebKitInputMethodContext *c, GdkEventKey *e) { (void)c; (void)e; return FALSE; }
static void im_reset(WebKitInputMethodContext *c) { g_clear_pointer(&((DesktopIm *)c)->preedit, g_free); }
static void desktop_im_finalize(GObject *o) { g_free(((DesktopIm *)o)->preedit); G_OBJECT_CLASS(desktop_im_parent_class)->finalize(o); }
static void desktop_im_init(DesktopIm *self) { (void)self; }
static void desktop_im_class_init(DesktopImClass *k) {
    WebKitInputMethodContextClass *c = WEBKIT_INPUT_METHOD_CONTEXT_CLASS(k);
    G_OBJECT_CLASS(k)->finalize = desktop_im_finalize;
    c->notify_focus_in = im_focus_in; c->notify_focus_out = im_focus_out; c->notify_cursor_area = im_area;
    c->get_preedit = im_preedit; c->filter_key_event = im_filter; c->reset = im_reset;
}
static void im_set_preedit(char *text, guint cursor) {
    gboolean had = im->preedit && *im->preedit, has = *text != 0;
    if (!had && !has) { g_free(text); return; }
    if (!had) g_signal_emit_by_name(im, "preedit-started");
    g_free(im->preedit); im->preedit = text; im->cursor = cursor;
    g_signal_emit_by_name(im, "preedit-changed");
    if (!has) g_signal_emit_by_name(im, "preedit-finished");
}

/* ---- pictures ---- */
static void schedule_capture(void);
static gboolean capture(gpointer unused) {
    (void)unused; capture_timer = 0;
    if (!dirty || !visible || closing) return G_SOURCE_REMOVE;
    int slot = -1; gboolean any_busy = FALSE;
    for (int i = 0; i < SLOTS; i++) { if (!slot_busy[i]) { if (slot < 0) slot = i; } else any_busy = TRUE; }
    if (slot < 0) return G_SOURCE_REMOVE; /* a returned slot reschedules */
    cairo_surface_t *source = gtk_offscreen_window_get_surface(GTK_OFFSCREEN_WINDOW(window));
    if (!source) return G_SOURCE_REMOVE;
    int w = gtk_widget_get_allocated_width(window), h = gtk_widget_get_allocated_height(window);
    size_t stride = (size_t)w * 4, need = stride * (size_t)h;
    if (need > slot_len) {
        if (any_busy) return G_SOURCE_REMOVE;
        size_t cap = (need + 0xffff) & ~(size_t)0xffff;
        if (shared) munmap(shared, shared_len);
        shared = NULL; slot_len = 0; shared_len = cap * SLOTS;
        if (ftruncate(PICTURES, (off_t)shared_len)) return G_SOURCE_REMOVE;
        void *map = mmap(NULL, shared_len, PROT_READ | PROT_WRITE, MAP_SHARED, PICTURES, 0);
        if (map == MAP_FAILED) return G_SOURCE_REMOVE;
        shared = map; slot_len = cap; slot = 0;
    }
    uint8_t *to = shared + slot_len * (size_t)slot;
    cairo_surface_t *target = cairo_image_surface_create_for_data(to, CAIRO_FORMAT_ARGB32, w, h, (int)stride);
    cairo_t *cr = cairo_create(target);
    cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
    cairo_set_source_surface(cr, source, 0, 0); cairo_paint(cr); cairo_destroy(cr);
    cairo_surface_flush(target); cairo_surface_destroy(target);
    dirty = FALSE; slot_busy[slot] = TRUE; last_capture = g_get_monotonic_time();
    GByteArray *b = g_byte_array_new();
    put_u32(b, (uint32_t)slot); uint64_t offset = slot_len * (size_t)slot; put(b, &offset, 8);
    put_u32(b, (uint32_t)w); put_u32(b, (uint32_t)h); send_message('F', b);
    return G_SOURCE_REMOVE;
}
static void schedule_capture(void) {
    if (capture_timer || !dirty || !visible) return;
    gint64 wait = last_capture + (gint64)interval_ms * 1000 - g_get_monotonic_time();
    capture_timer = wait > 0 ? g_timeout_add((guint)(wait / 1000) + 1, capture, NULL)
                             : g_idle_add_full(GDK_PRIORITY_REDRAW + 5, capture, NULL, NULL);
}
static gboolean on_damage(GtkWidget *w, GdkEventExpose *e, gpointer u) {
    (void)w; (void)e; (void)u; dirty = TRUE; schedule_capture(); return FALSE;
}

/* ---- browser events ---- */
static uint32_t remember(GHashTable *table, gpointer object) {
    uint32_t id = ++next_id; g_hash_table_insert(table, GUINT_TO_POINTER(id), g_object_ref(object)); return id;
}
static gboolean on_policy(WebKitWebView *v, WebKitPolicyDecision *d, WebKitPolicyDecisionType type, gpointer u) {
    (void)v; (void)u;
    const char *uri = NULL; uint8_t flags = 0;
    if (type == WEBKIT_POLICY_DECISION_TYPE_RESPONSE) {
        WebKitResponsePolicyDecision *r = WEBKIT_RESPONSE_POLICY_DECISION(d);
        if (!webkit_response_policy_decision_is_mime_type_supported(r)) { webkit_policy_decision_ignore(d); return TRUE; }
        if (!webkit_response_policy_decision_is_main_frame_main_resource(r)) { webkit_policy_decision_use(d); return TRUE; }
        uri = webkit_uri_request_get_uri(webkit_response_policy_decision_get_request(r)); flags = 4;
    } else {
        WebKitNavigationAction *a = webkit_navigation_policy_decision_get_navigation_action(WEBKIT_NAVIGATION_POLICY_DECISION(d));
        uri = webkit_uri_request_get_uri(webkit_navigation_action_get_request(a));
        if (webkit_navigation_action_is_user_gesture(a)) flags |= 1;
        if (type == WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION) flags |= 2;
    }
    GByteArray *b = g_byte_array_new();
    put_u32(b, remember(decisions, d)); put_u8(b, flags); put_text(b, uri); send_message('N', b);
    return TRUE;
}
static GtkWidget *on_create(WebKitWebView *v, WebKitNavigationAction *a, gpointer u) {
    /* window.open() asks here first; the desktop decides, and no second view ever exists. */
    (void)v; (void)u; GByteArray *b = g_byte_array_new();
    put_u32(b, 0); put_u8(b, 2 | (webkit_navigation_action_is_user_gesture(a) ? 1 : 0));
    put_text(b, webkit_uri_request_get_uri(webkit_navigation_action_get_request(a))); send_message('N', b);
    return NULL;
}
static void on_scheme(WebKitURISchemeRequest *r, gpointer u) {
    (void)u; GByteArray *b = g_byte_array_new();
    SoupMessageHeaders *h = webkit_uri_scheme_request_get_http_headers(r);
    put_u32(b, remember(requests, r)); put_text(b, webkit_uri_scheme_request_get_http_method(r));
    put_text(b, webkit_uri_scheme_request_get_uri(r));
    put_text(b, h ? soup_message_headers_get_one(h, "Range") : NULL); send_message('Q', b);
}
static void on_message(WebKitUserContentManager *m, WebKitJavascriptResult *r, gpointer u) {
    (void)m; (void)u; JSCValue *v = webkit_javascript_result_get_js_value(r);
    if (!jsc_value_is_string(v)) return;
    char *s = jsc_value_to_string(v); GByteArray *b = g_byte_array_new();
    put_text(b, webkit_web_view_get_uri(WEBKIT_WEB_VIEW(web))); put_text(b, s); send_message('G', b); g_free(s);
}
static void on_load(WebKitWebView *v, WebKitLoadEvent e, gpointer u) {
    (void)u;
    if (e == WEBKIT_LOAD_COMMITTED) send_text('B', webkit_web_view_get_uri(v));
    if (e == WEBKIT_LOAD_FINISHED) send_text('L', webkit_web_view_get_uri(v));
}
static gboolean on_load_failed(WebKitWebView *v, WebKitLoadEvent e, const char *uri, GError *error, gpointer u) {
    (void)v; (void)e; (void)uri; (void)u;
    /* A navigation the desktop refused is reported as a cancelled load. */
    if (!g_error_matches(error, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED)
        && !g_error_matches(error, WEBKIT_POLICY_ERROR, WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE))
        send_text('E', error->message);
    return FALSE;
}
static void on_crash(WebKitWebView *v, WebKitWebProcessTerminationReason reason, gpointer u) {
    (void)v; (void)u; if (reason != WEBKIT_WEB_PROCESS_TERMINATED_BY_API) send_message('X', NULL);
}
static void on_page_close(WebKitWebView *v, gpointer u) { (void)v; (void)u; send_message('W', NULL); }
static gboolean on_permission(WebKitWebView *v, WebKitPermissionRequest *r, gpointer u) {
    (void)v; (void)u; webkit_permission_request_deny(r); return TRUE;
}
static gboolean on_dialog(WebKitWebView *v, WebKitScriptDialog *d, gpointer u) {
    (void)v; (void)u; WebKitScriptDialogType t = webkit_script_dialog_get_dialog_type(d);
    if (t == WEBKIT_SCRIPT_DIALOG_CONFIRM || t == WEBKIT_SCRIPT_DIALOG_BEFORE_UNLOAD_CONFIRM) webkit_script_dialog_confirm_set_confirmed(d, TRUE);
    return TRUE;
}
static gboolean refuse(void) { return TRUE; }
static gboolean on_file_chooser(WebKitWebView *v, WebKitFileChooserRequest *r, gpointer u) {
    (void)v; (void)u; webkit_file_chooser_request_cancel(r); return TRUE;
}
static void on_download(WebKitWebContext *c, WebKitDownload *d, gpointer u) { (void)c; (void)u; webkit_download_cancel(d); }
static void on_option_close(WebKitOptionMenu *m, gpointer u) {
    (void)u; if (m == option_menu) { g_clear_object(&option_menu); send_message('q', NULL); }
}
static gboolean on_option_menu(WebKitWebView *v, WebKitOptionMenu *m, GdkEvent *e, GdkRectangle *r, gpointer u) {
    (void)v; (void)e; (void)u; if (!offscreen) return FALSE;
    g_set_object(&option_menu, m); g_signal_connect(m, "close", G_CALLBACK(on_option_close), NULL);
    GByteArray *b = g_byte_array_new(); guint n = webkit_option_menu_get_n_items(m);
    put_u32(b, (uint32_t)r->x); put_u32(b, (uint32_t)r->y); put_u32(b, (uint32_t)r->width); put_u32(b, (uint32_t)r->height); put_u32(b, n);
    for (guint i = 0; i < n; i++) {
        WebKitOptionMenuItem *it = webkit_option_menu_get_item(m, i);
        put_u8(b, (webkit_option_menu_item_is_enabled(it) ? 1 : 0) | (webkit_option_menu_item_is_selected(it) ? 2 : 0) | (webkit_option_menu_item_is_group_label(it) ? 4 : 0));
        put_text(b, webkit_option_menu_item_get_label(it));
    }
    send_message('O', b); return TRUE;
}
static gboolean on_delete(GtkWidget *w, GdkEvent *e, gpointer u) { (void)w; (void)e; (void)u; send_message('W', NULL); return TRUE; }

static void on_eval(GObject *o, GAsyncResult *res, gpointer id) {
    GError *error = NULL; JSCValue *v = webkit_web_view_evaluate_javascript_finish(WEBKIT_WEB_VIEW(o), res, &error);
    GByteArray *b = g_byte_array_new(); put_u32(b, GPOINTER_TO_UINT(id)); put_u8(b, v != NULL);
    char *s = v ? jsc_value_to_json(v, 0) : g_strdup(error->message);
    put_text(b, s ? s : "null"); g_free(s); send_message('V', b);
    g_clear_object(&v); g_clear_error(&error);
}
static void on_cookies(GObject *o, GAsyncResult *res, gpointer u) {
    (void)u; GError *error = NULL; GList *all = webkit_cookie_manager_get_cookies_finish(WEBKIT_COOKIE_MANAGER(o), res, &error);
    GByteArray *b = g_byte_array_new(); put_u32(b, g_list_length(all));
    for (GList *l = all; l; l = l->next) {
        put_text(b, soup_cookie_get_name(l->data)); put_text(b, soup_cookie_get_domain(l->data)); put_text(b, soup_cookie_get_value(l->data));
    }
    g_list_free_full(all, (GDestroyNotify)soup_cookie_free); g_clear_error(&error); send_message('K', b);
}

/* ---- commands ---- */
static GdkDevice *device(gboolean keyboard) {
    GdkSeat *seat = gdk_display_get_default_seat(gdk_display_get_default());
    return !seat ? NULL : keyboard ? gdk_seat_get_keyboard(seat) : gdk_seat_get_pointer(seat);
}
static void deliver(GdkEvent *e, GtkWidget *to, gboolean keyboard) {
    e->any.window = g_object_ref(gtk_widget_get_window(to)); e->any.send_event = FALSE;
    GdkDevice *d = device(keyboard); if (d) gdk_event_set_device(e, d);
    gtk_widget_event(to, e); gdk_event_free(e);
}
static guint32 now(void) { return (guint32)(g_get_monotonic_time() / 1000); }
static void set_focus(gboolean on) {
    GdkEvent *e = gdk_event_new(GDK_FOCUS_CHANGE); e->focus_change.in = on;
    if (on) gtk_widget_grab_focus(web);
    GdkEvent *inner = gdk_event_copy(e);
    deliver(e, window, TRUE);
    /* on_window_focus kept GtkWindow from passing this on. */
    inner->any.window = g_object_ref(gtk_widget_get_window(web)); gtk_widget_send_focus_change(web, inner); gdk_event_free(inner);
}
/* GtkWindow's own handler asks the display server where the pointer is over a window it does not have. */
static gboolean on_window_focus(GtkWidget *w, GdkEvent *e, gpointer u) { (void)w; (void)e; (void)u; return TRUE; }
static void key_event(guint keyval, guint state, gboolean down) {
    GdkEvent *e = gdk_event_new(down ? GDK_KEY_PRESS : GDK_KEY_RELEASE);
    e->key.time = now(); e->key.state = state; e->key.keyval = keyval;
    GdkKeymapKey *keys = NULL; gint n = 0;
    if (gdk_keymap_get_entries_for_keyval(gdk_keymap_get_for_display(gdk_display_get_default()), keyval, &keys, &n) && n) {
        e->key.hardware_keycode = (guint16)keys[0].keycode; e->key.group = (guint8)keys[0].group;
    }
    g_free(keys);
    char text[7] = {0}; gunichar c = gdk_keyval_to_unicode(keyval);
    if (c && c >= 0x20) g_unichar_to_utf8(c, text);
    e->key.string = g_strdup(text); e->key.length = (gint)strlen(text);
    deliver(e, web, TRUE);
}
static void pointer_event(Reader *r) {
    uint8_t kind = get_u8(r); double x = get_f64(r), y = get_f64(r); guint state = get_u32(r) | held_buttons;
    if (kind == 'm') {
        GdkEvent *e = gdk_event_new(GDK_MOTION_NOTIFY); e->motion.time = now(); e->motion.x = e->motion.x_root = x;
        e->motion.y = e->motion.y_root = y; e->motion.state = state; deliver(e, web, FALSE);
    } else if (kind == 'd' || kind == 'u') {
        guint button = get_u8(r); if (button < 1 || button > 9) return;
        GdkEvent *e = gdk_event_new(kind == 'd' ? GDK_BUTTON_PRESS : GDK_BUTTON_RELEASE);
        e->button.time = now(); e->button.x = e->button.x_root = x; e->button.y = e->button.y_root = y;
        e->button.button = button; e->button.state = state;
        guint mask = button <= 5 ? GDK_BUTTON1_MASK << (button - 1) : 0;
        if (kind == 'd') held_buttons |= mask; else held_buttons &= ~mask;
        deliver(e, web, FALSE);
    } else if (kind == 'w') {
        double dx = get_f64(r), dy = get_f64(r);
        GdkEvent *e = gdk_event_new(GDK_SCROLL); e->scroll.time = now(); e->scroll.x = e->scroll.x_root = x;
        e->scroll.y = e->scroll.y_root = y; e->scroll.state = state; e->scroll.direction = GDK_SCROLL_SMOOTH;
        e->scroll.delta_x = dx; e->scroll.delta_y = dy; deliver(e, web, FALSE);
    } else if (kind == 'l') {
        GdkEvent *e = gdk_event_new(GDK_LEAVE_NOTIFY); e->crossing.time = now(); e->crossing.x = x; e->crossing.y = y;
        e->crossing.mode = GDK_CROSSING_NORMAL; e->crossing.detail = GDK_NOTIFY_ANCESTOR; e->crossing.state = state;
        deliver(e, web, FALSE);
    }
}
static void answer_request(Reader *r) {
    gpointer id = GUINT_TO_POINTER(get_u32(r)); uint32_t status = get_u32(r);
    char *mime = get_text(r), *headers = get_text(r);
    WebKitURISchemeRequest *request = g_hash_table_lookup(requests, id);
    if (request && !r->bad) {
        gsize n = (gsize)(r->end - r->at);
        GInputStream *stream = g_memory_input_stream_new_from_data(g_memdup2(r->at, n), (gssize)n, g_free);
        WebKitURISchemeResponse *answer = webkit_uri_scheme_response_new(stream, (gint64)n);
        webkit_uri_scheme_response_set_status(answer, status, NULL);
        if (*mime) webkit_uri_scheme_response_set_content_type(answer, mime);
        SoupMessageHeaders *h = soup_message_headers_new(SOUP_MESSAGE_HEADERS_RESPONSE);
        char **lines = g_strsplit(headers, "\n", -1);
        for (char **l = lines; *l; l++) {
            char *colon = strchr(*l, ':');
            if (colon) { *colon = 0; soup_message_headers_append(h, *l, g_strstrip(colon + 1)); }
        }
        g_strfreev(lines); webkit_uri_scheme_response_set_http_headers(answer, h);
        webkit_uri_scheme_request_finish_with_response(request, answer);
        g_object_unref(answer); g_object_unref(stream);
    }
    g_hash_table_remove(requests, id); g_free(mime); g_free(headers);
}
static gboolean handle(gpointer raw) {
    Message *m = raw; Reader r = { m->data, m->data + m->len, FALSE }; WebKitWebView *v = WEBKIT_WEB_VIEW(web);
    switch (m->kind) {
    case 'S': { char *s = get_text(&r); uint8_t end = get_u8(&r);
        WebKitUserScript *u = webkit_user_script_new(s, WEBKIT_USER_CONTENT_INJECT_TOP_FRAME,
            end ? WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_END : WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START, NULL, NULL);
        webkit_user_content_manager_add_script(content, u); webkit_user_script_unref(u); g_free(s); break; }
    case 'L': { char *s = get_text(&r); webkit_web_view_load_uri(v, s); g_free(s); break; }
    case 'E': { uint32_t id = get_u32(&r); char *s = get_text(&r);
        webkit_web_view_evaluate_javascript(v, s, -1, NULL, NULL, NULL, id ? on_eval : NULL, GUINT_TO_POINTER(id)); g_free(s); break; }
    case 'D': { gpointer id = GUINT_TO_POINTER(get_u32(&r)); WebKitPolicyDecision *d = g_hash_table_lookup(decisions, id);
        if (d) { if (get_u8(&r)) webkit_policy_decision_use(d); else webkit_policy_decision_ignore(d); }
        g_hash_table_remove(decisions, id); break; }
    case 'R': answer_request(&r); break;
    case 'Z': { int w = (int)get_u32(&r), h = (int)get_u32(&r); double zoom = get_f64(&r);
        view_w = CLAMP(w, 1, 8192); view_h = CLAMP(h, 1, 8192);
        if (offscreen) {
            gtk_widget_set_size_request(web, view_w, view_h);
            webkit_web_view_set_zoom_level(v, CLAMP(zoom, 0.25, 5.)); dirty = TRUE; schedule_capture();
        } break; }
    case 'P': pointer_event(&r); break;
    case 'k': { guint key = get_u32(&r), state = get_u32(&r); key_event(key, state, get_u8(&r)); break; }
    case 'f': set_focus(get_u8(&r)); break;
    case 't': { char *s = get_text(&r); im_set_preedit(g_strdup(""), 0); g_signal_emit_by_name(im, "committed", s); g_free(s); break; }
    case 'p': { char *s = get_text(&r); im_set_preedit(s, get_u32(&r)); break; }
    case 'o': { uint32_t i = get_u32(&r);
        if (option_menu) {
            WebKitOptionMenu *menu = option_menu; option_menu = NULL;
            if (i < webkit_option_menu_get_n_items(menu)) webkit_option_menu_activate_item(menu, i);
            webkit_option_menu_close(menu); g_object_unref(menu);
        } break; }
    case 'A': { uint32_t i = get_u32(&r); if (i < SLOTS) slot_busy[i] = FALSE; schedule_capture(); break; }
    case 'I': interval_ms = CLAMP(get_u32(&r), 4, 1000); break;
    case 'v': visible = get_u8(&r); if (visible) { dirty = TRUE; schedule_capture(); } break;
    case 'M': webkit_web_view_set_is_muted(v, get_u8(&r)); break;
    case 'T': { char *s = get_text(&r); gtk_window_set_title(GTK_WINDOW(window), s); g_free(s); break; }
    case 'w': gtk_window_present(GTK_WINDOW(window)); break;
    case 'r': webkit_web_view_reload(v); break;
    case 'K': { char *s = get_text(&r);
        webkit_cookie_manager_get_cookies(webkit_website_data_manager_get_cookie_manager(webkit_web_context_get_website_data_manager(context)), s, NULL, on_cookies, NULL);
        g_free(s); break; }
    case 'Y': { char *name = get_text(&r), *domain = get_text(&r), *value = get_text(&r);
        SoupCookie *c = soup_cookie_new(name, value, domain, "/", 3600);
        webkit_cookie_manager_add_cookie(webkit_website_data_manager_get_cookie_manager(webkit_web_context_get_website_data_manager(context)), c, NULL, NULL, NULL);
        soup_cookie_free(c); g_free(name); g_free(domain); g_free(value); break; }
    default: break;
    }
    g_free(m); return G_SOURCE_REMOVE;
}
static gboolean quit(gpointer u) { (void)u; closing = TRUE; gtk_main_quit(); return G_SOURCE_REMOVE; }
static gpointer read_commands(gpointer u) {
    (void)u;
    for (;;) {
        uint8_t head[5]; uint32_t len;
        if (!read_all(head, 5)) break;
        memcpy(&len, head, 4); if (len > MAX_MESSAGE) break;
        Message *m = g_malloc(sizeof(Message) + len); m->kind = head[4]; m->len = len;
        if (!read_all(m->data, len)) { g_free(m); break; }
        g_main_context_invoke_full(NULL, G_PRIORITY_DEFAULT, handle, m, NULL);
    }
    g_main_context_invoke(NULL, quit, NULL); return NULL;
}

/* WebKit aborts when its sandbox cannot start, so ask bubblewrap for the same namespaces first. */
static gboolean sandbox_works(void) {
    char *argv[] = { "bwrap", "--ro-bind", "/", "/", "--unshare-user", "--unshare-pid", "--unshare-uts", "--unshare-ipc", "--proc", "/proc", "--dev", "/dev", "true", NULL };
    char *proxy = g_find_program_in_path("xdg-dbus-proxy"); gint status = 1; gboolean ran = FALSE;
    if (proxy) ran = g_spawn_sync(NULL, argv, NULL, G_SPAWN_SEARCH_PATH | G_SPAWN_STDOUT_TO_DEV_NULL | G_SPAWN_STDERR_TO_DEV_NULL, NULL, NULL, NULL, NULL, &status, NULL);
    g_free(proxy); return ran && g_spawn_check_wait_status(status, NULL);
}

/* argv: offscreen|window WIDTH HEIGHT TITLE SCHEME CONTROL_FD PICTURES_FD */
int twilight_webview_main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc == 2 && !strcmp(argv[1], "--version")) {
        printf("WebKitGTK %u.%u.%u\n", webkit_get_major_version(), webkit_get_minor_version(), webkit_get_micro_version()); return 0;
    }
    if (argc != 8) { fprintf(stderr, "twilight-webview is started by Twilight Echo\n"); return 2; }
    offscreen = !strcmp(argv[1], "offscreen"); view_w = MAX(atoi(argv[2]), 1); view_h = MAX(atoi(argv[3]), 1);
    CONTROL = atoi(argv[6]); PICTURES = atoi(argv[7]);
    int kind; socklen_t kind_len = sizeof kind;
    if (getsockopt(CONTROL, SOL_SOCKET, SO_TYPE, &kind, &kind_len)) { fprintf(stderr, "twilight-webview is started by Twilight Echo\n"); return 2; }
    /* Neither end may leak into WebKit's own processes. */
    fcntl(CONTROL, F_SETFD, FD_CLOEXEC); fcntl(PICTURES, F_SETFD, FD_CLOEXEC);
    if (!gtk_init_check(NULL, NULL)) { send_text('E', "no display"); return 3; }
    decisions = g_hash_table_new_full(NULL, NULL, NULL, g_object_unref);
    requests = g_hash_table_new_full(NULL, NULL, NULL, g_object_unref);

    context = webkit_web_context_new_ephemeral();
    gboolean sandboxed = sandbox_works();
    webkit_web_context_set_sandbox_enabled(context, sandboxed);
    webkit_web_context_set_spell_checking_enabled(context, FALSE);
    g_signal_connect(context, "download-started", G_CALLBACK(on_download), NULL);
    if (*argv[5]) {
        webkit_web_context_register_uri_scheme(context, argv[5], on_scheme, NULL, NULL);
        WebKitSecurityManager *security = webkit_web_context_get_security_manager(context);
        webkit_security_manager_register_uri_scheme_as_secure(security, argv[5]);
        webkit_security_manager_register_uri_scheme_as_cors_enabled(security, argv[5]);
    }
    content = webkit_user_content_manager_new();
    g_signal_connect(content, "script-message-received::twilight", G_CALLBACK(on_message), NULL);
    webkit_user_content_manager_register_script_message_handler(content, "twilight");
    WebKitSettings *settings = webkit_settings_new_with_settings(
        "enable-developer-extras", FALSE, "enable-html5-database", FALSE, "javascript-can-open-windows-automatically", TRUE,
        "enable-back-forward-navigation-gestures", FALSE, "enable-webgl", TRUE, "media-playback-requires-user-gesture", FALSE, NULL);
    web = g_object_new(WEBKIT_TYPE_WEB_VIEW, "web-context", context, "user-content-manager", content, "settings", settings, NULL);
    g_object_unref(settings);
    window = offscreen ? gtk_offscreen_window_new() : gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window), argv[4]);
    /* An offscreen window never becomes smaller than its default size; it follows the view instead. */
    if (!offscreen) gtk_window_set_default_size(GTK_WINDOW(window), view_w, view_h);
    gtk_container_add(GTK_CONTAINER(window), web);

    g_signal_connect(web, "decide-policy", G_CALLBACK(on_policy), NULL);
    g_signal_connect(web, "create", G_CALLBACK(on_create), NULL);
    g_signal_connect(web, "load-changed", G_CALLBACK(on_load), NULL);
    g_signal_connect(web, "load-failed", G_CALLBACK(on_load_failed), NULL);
    g_signal_connect(web, "web-process-terminated", G_CALLBACK(on_crash), NULL);
    g_signal_connect(web, "close", G_CALLBACK(on_page_close), NULL);
    g_signal_connect(web, "permission-request", G_CALLBACK(on_permission), NULL);
    g_signal_connect(web, "script-dialog", G_CALLBACK(on_dialog), NULL);
    g_signal_connect(web, "context-menu", G_CALLBACK(refuse), NULL);
    g_signal_connect(web, "print", G_CALLBACK(refuse), NULL);
    g_signal_connect(web, "run-file-chooser", G_CALLBACK(on_file_chooser), NULL);
    g_signal_connect(web, "show-option-menu", G_CALLBACK(on_option_menu), NULL);
    if (offscreen) {
        im = g_object_new(desktop_im_get_type(), NULL);
        webkit_web_view_set_input_method_context(WEBKIT_WEB_VIEW(web), WEBKIT_INPUT_METHOD_CONTEXT(im));
        gtk_widget_set_size_request(web, view_w, view_h);
        g_signal_connect(window, "damage-event", G_CALLBACK(on_damage), NULL);
        g_signal_connect(window, "focus-in-event", G_CALLBACK(on_window_focus), NULL);
        g_signal_connect(window, "focus-out-event", G_CALLBACK(on_window_focus), NULL);
    } else {
        im = g_object_new(desktop_im_get_type(), NULL);
        g_signal_connect(window, "delete-event", G_CALLBACK(on_delete), NULL);
    }
    gtk_widget_show_all(window);

    GByteArray *hello = g_byte_array_new(); put_u8(hello, sandboxed); send_message('H', hello);
    g_thread_unref(g_thread_new("twilight-commands", read_commands, NULL));
    gtk_main();
    gtk_widget_destroy(window);
    return 0;
}
