// Source view notifications, context-menu actions and the view's own undo manager.
@interface WBSourceView : WBLineTextView
@property(nonatomic,readonly) BOOL gpuiAccessibilityFocusRequested;
@property(nonatomic,weak) WBTerminal *fontSurface;
@property(nonatomic,strong) NSFont *terminalFace,*documentFace;
@property(nonatomic) uint64_t faceEpoch;
@property(nonatomic) BOOL needsStyle;
@property(nonatomic) BOOL diffStyle;
@property(nonatomic) int codexAction;
@property(nonatomic) NSUInteger taskLink;
@property(nonatomic) BOOL taskLog;
@property(nonatomic) BOOL taskOutput;
@property(nonatomic) NSRange actionRange;
@property(nonatomic) uint64_t revision;
@property(nonatomic,strong) NSUndoManager *sourceUndo;
@property(nonatomic,copy) NSString *commentMarker;
@property(nonatomic,strong) NSData *syntaxSpans;
@property(nonatomic) BOOL orderedSpans;
@property(nonatomic) NSRange painted;
@property(nonatomic) BOOL paintScheduled;
@end
static void wb_visible_syntax(WBSourceView *text);
@implementation WBSourceView
#include "accessibility_focus.inc"
- (void)viewportChanged:(NSNotification *)note {
    if(self.paintScheduled||!self.syntaxSpans.length)return;
    self.paintScheduled=YES;
    __weak WBSourceView *weak=self;
    dispatch_async(dispatch_get_main_queue(),^{
        WBSourceView *view=weak;
        if(!view)return;
        @autoreleasepool { wb_visible_syntax(view); }
        view.paintScheduled=NO;
    });
}
- (void)viewDidUnhide {
    [super viewDidUnhide];
    [self viewportChanged:nil];
}
- (void)viewDidMoveToWindow{
    [super viewDidMoveToWindow];
    if(self.window)[self viewportChanged:nil];
}
- (void)clickedOnLink:(id)link atIndex:(NSUInteger)index {
    if(self.taskLog && [link isKindOfClass:NSNumber.class]){
        self.taskLink=[link unsignedIntegerValue];
        return;
    }
    [super clickedOnLink:link atIndex:index];
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    NSMenu *menu=[super menuForEvent:event] ?: [NSMenu new];
    if(!self.taskLog && !self.hasMarkedText)[self addContextItems:menu];
    return menu;
}
- (void)addContextItems:(NSMenu *)menu {
    BOOL selected=self.selectedRange.length>0;
    if(menu.numberOfItems)[menu addItem:NSMenuItem.separatorItem];
    NSArray *titles=selected?@[@"发送所选内容到 Codex",@"将所选内容加入 Codex 上下文"]:@[@"发送位置到 Codex",@"将位置加入 Codex 上下文"];
    for(int i=0;i<2;i++){
        NSMenuItem *item=[menu addItemWithTitle:titles[i] action:@selector(workbenchContext:) keyEquivalent:@""];
        item.target=self;
        item.tag=i+1;
    }
}
- (void)workbenchContext:(NSMenuItem *)sender {
    if(self.hasMarkedText || self.selectedRange.location==NSNotFound)return;
    self.actionRange=self.selectedRange;
    self.codexAction=(int)sender.tag;
}
- (NSUndoManager *)undoManager {
    if (!_sourceUndo) _sourceUndo=[NSUndoManager new];
    return _sourceUndo;
}
- (void)didChangeText {
    self.codexAction=0;
    self.revision++;
    self.syntaxSpans=nil;
    [(WBLineRuler *)self.enclosingScrollView.verticalRulerView finishEdit];
    [super didChangeText];
}
@end
static WBSourceView *wb_source(void *ptr) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    return scroll.documentView;
}
int wb_context_action(void *ptr){
    WBSourceView *view=wb_source(ptr);
    int action=view.codexAction;
    view.codexAction=0;
    return action && !view.hasMarkedText && NSEqualRanges(view.actionRange,view.selectedRange)?action:0;
}
bool wb_context_probe(void *ptr){
    WBSourceView *view=wb_source(ptr);
    if(!testing || !view.window || !view.selectedRange.length)return false;
#ifdef WB_FIXTURES
    if(!wbCopyProbe())return false;
#endif
    // Exercise the actual menu command on the current selection without
    // synthesizing a right click, which may make AppKit select another word.
    NSMenu *menu=[NSMenu new];
    [view addContextItems:menu];
    NSMenuItem *item=menu.itemArray.lastObject;
    if(item.action!=@selector(workbenchContext:) || item.tag!=2)return false;
    [menu performActionForItemAtIndex:menu.numberOfItems-1];
    return view.codexAction==2;
}
