#import <AppKit/AppKit.h>
#import <objc/runtime.h>
@interface WBTerminal : NSView
@end
@implementation WBTerminal
- (BOOL)acceptsFirstResponder {return YES;}
@end
#include "../native/project_undo.inc"

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSWindow *window=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,600,320)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
        WBTerminal *pane=[WBTerminal new];
        window.contentView=pane;
        assert([window makeFirstResponder:pane]);
        for(NSUInteger i=0;i<12;i++){
            void *p=wb_project_tab_closed(i,100+i);
            assert(wb_project_redo_launch(p)==NSNotFound);
            assert(wb_project_tab_restore(p)==i);
            assert(!wb_project_undo_launch(p,300+i));
            assert(wb_project_tab_reclose(p,11-i));
            assert(wb_project_tab_restore(p)==11-i);
            assert(wb_project_undo_launch(p,100+i));
            assert(!wb_project_tab_reclose(p,0));
            assert(wb_project_redo_launch(p)==100+i);
            assert(wb_project_tab_restore(p)==NSNotFound);
            wb_attach_project_history(p,(__bridge void *)pane);
            wb_release_project_undo(p);
            NSUndoManager *remaining=wbReopenedHistory(window);
            assert(remaining && !remaining.canUndo);
            if(remaining.canRedo)[remaining redo];
            assert(!remaining.canUndo);
            assert([window makeFirstResponder:nil] && wbReopenedHistory(window)==nil);
            assert([window makeFirstResponder:pane] && wbReopenedHistory(window)==remaining);
            wb_branch_window_history();
            assert(wbReopenedHistory(window)==nil);
        }
        puts("Window history reordered=12 identity=true stale_blocked=true focus=true branch=true");
    }
}
