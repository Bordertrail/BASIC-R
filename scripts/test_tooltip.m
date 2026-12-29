#import <AppKit/AppKit.h>
#include "../native/tooltip.inc"

@interface HelpHost : NSView
@property BOOL flip;
@property NSRect last;
@property NSInteger active;
@end
@implementation HelpHost
- (BOOL)isFlipped { return self.flip; }
- (NSToolTipTag)addToolTipRect:(NSRect)rect owner:(id)owner userData:(void *)data {
    self.last = rect;
    self.active++;
    return [super addToolTipRect:rect owner:owner userData:data];
}
- (void)removeToolTip:(NSToolTipTag)tag {
    self.active--;
    [super removeToolTip:tag];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        HelpHost *view = [[HelpHost alloc] initWithFrame:NSMakeRect(0,0,310,210)];
        NSString *text = @"修复 🔍\nHEAD → main\ne\u0301";
        const uint8_t *bytes = (const uint8_t *)text.UTF8String;
        size_t count = strlen(text.UTF8String);
        void *host = (__bridge void *)view;
        assert(!wb_help_region(host,0,0,10,10,bytes,0));
        assert(!wb_help_region(host,0,220,100,20,bytes,count));
        for (int i = 0; i < 200; i++) {
            view.flip = i % 2;
            void *token = wb_help_region(host,260,15,100,20,bytes,count);
            assert(token && view.active == 1);
            assert(NSEqualRects(view.last,NSMakeRect(260,view.flip ? 15 : 175,50,20)));
            WBHelpRegion *region = (__bridge WBHelpRegion *)token;
            assert([[region view:view stringForToolTip:region.tag point:NSZeroPoint userData:NULL] isEqual:text]);
            assert(![region view:view stringForToolTip:region.tag+1 point:NSZeroPoint userData:NULL]);
            wb_remove_help_region(token);
            assert(!view.active);
        }
        void *detached = wb_help_region(host,1,2,100,20,bytes,count);
        view = nil;
        wb_remove_help_region(detached);
        puts("Help regions cycles=200 clipped=true flipped=true utf8=true stale_tag=false");
    }
}
