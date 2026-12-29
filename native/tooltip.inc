// GPUI paints many rows into a single NSView. Give AppKit the visible
// portion of each help region without adding views that intercept input.
@interface WBHelpRegion : NSObject <NSViewToolTipOwner>
@property(weak) NSView *host;
@property(copy) NSString *text;
@property NSToolTipTag tag;
@end

@implementation WBHelpRegion
- (NSString *)view:(NSView *)view stringForToolTip:(NSToolTipTag)tag
             point:(NSPoint)point userData:(void *)data {
    if (view != self.host || tag != self.tag || view.window.attachedSheet) return nil;
    return self.text;
}
@end

void *wb_help_region(void *ptr, double x, double y, double width, double height,
                     const uint8_t *utf8, size_t length) {
    NSView *view = (__bridge NSView *)ptr;
    NSRect bounds = view.bounds;
    NSRect rect = NSMakeRect(NSMinX(bounds) + x,
        view.isFlipped ? NSMinY(bounds) + y : NSMaxY(bounds) - y - height,
        width, height);
    rect = NSIntersectionRect(rect, bounds);
    if (NSIsEmptyRect(rect) || !length) return NULL;
    WBHelpRegion *region = [WBHelpRegion new];
    region.host = view;
    region.text = [[NSString alloc] initWithBytes:utf8 length:length encoding:NSUTF8StringEncoding];
    region.tag = [view addToolTipRect:rect owner:region userData:NULL];
    return (__bridge_retained void *)region;
}

void wb_remove_help_region(void *ptr) {
    WBHelpRegion *region = (__bridge_transfer WBHelpRegion *)ptr;
    [region.host removeToolTip:region.tag];
}
