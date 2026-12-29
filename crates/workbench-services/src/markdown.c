#include <cmark-gfm.h>
#include <cmark-gfm-extension_api.h>
#include <cmark-gfm-core-extensions.h>

// The caller serializes extension registration and rendering. The returned
// string uses the default allocator and outlives both the tree and parser.
char *wb_render_markdown(const char *bytes, size_t length) {
    const int options = CMARK_OPT_VALIDATE_UTF8 | CMARK_OPT_FOOTNOTES;
    cmark_gfm_core_extensions_ensure_registered();
    cmark_parser *parser = cmark_parser_new(options);
    if (!parser) return NULL;
    const char *names[] = {"table", "tasklist", "strikethrough", "autolink"};
    for (size_t i = 0; i < sizeof(names) / sizeof(*names); ++i) {
        cmark_syntax_extension *extension = cmark_find_syntax_extension(names[i]);
        if (!extension || !cmark_parser_attach_syntax_extension(parser, extension)) {
            cmark_parser_free(parser);
            return NULL;
        }
    }
    cmark_parser_feed(parser, bytes, length);
    cmark_node *doc = cmark_parser_finish(parser);
    char *html = NULL;
    if (doc) {
        html = cmark_render_html(doc, options, cmark_parser_get_syntax_extensions(parser));
        cmark_node_free(doc);
    }
    cmark_parser_free(parser);
    return html;
}
void wb_free_markdown(char *html) {
    cmark_get_default_mem_allocator()->free(html);
}
