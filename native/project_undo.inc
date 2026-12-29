// A restored extra Shell has two reversible changes in BASIC: opening its
// parent window and closing the tab. AppKit owns the placement changes.
// Rust owns the decks, target identity, expiration and close decisions.
@interface WBProjectUndoPosition : NSObject
@property(nonatomic) NSUInteger slot;
@property(nonatomic,weak) WBProjectUndoPosition *child;
- (void)moveTo:(NSUInteger)slot using:(NSUndoManager *)manager;
@end
@implementation WBProjectUndoPosition
- (void)moveTo:(NSUInteger)slot using:(NSUndoManager *)manager {
    if(slot==NSNotFound && _child) {
        [manager removeAllActionsWithTarget:_child];
        _child=nil;
    }
    NSUInteger old=_slot;
    __weak NSUndoManager *history=manager;
    [manager registerUndoWithTarget:self handler:^(WBProjectUndoPosition *target){
        [target moveTo:old using:history];
    }];
    _slot=slot;
}
@end

@interface WBProjectUndo : NSObject
@property(nonatomic,strong) NSUndoManager *manager;
@property(nonatomic,strong) WBProjectUndoPosition *window;
@property(nonatomic,strong) WBProjectUndoPosition *tab;
@end
@implementation WBProjectUndo
@end

void *wb_project_tab_closed(NSUInteger index,NSUInteger windowID) {
    WBProjectUndo *state=[WBProjectUndo new];
    NSUndoManager *manager=[NSUndoManager new];
    manager.groupsByEvent=NO;
    state.manager=manager;
    state.window=[WBProjectUndoPosition new];
    state.window.slot=NSNotFound;
    [manager beginUndoGrouping];
    [state.window moveTo:windowID using:manager];
    [manager endUndoGrouping];
    state.tab=[WBProjectUndoPosition new];
    state.window.child=state.tab;
    state.tab.slot=index;
    [manager beginUndoGrouping];
    [state.tab moveTo:NSNotFound using:manager];
    [manager endUndoGrouping];
    return (__bridge_retained void *)state;
}
NSUInteger wb_project_tab_restore(void *ptr) {
    WBProjectUndo *state=(__bridge WBProjectUndo *)ptr;
    if(!state.tab || state.tab.slot!=NSNotFound || !state.manager.canUndo)return NSNotFound;
    [state.manager undo];
    return state.tab.slot;
}
bool wb_project_tab_reclose(void *ptr,NSUInteger index) {
    WBProjectUndo *state=(__bridge WBProjectUndo *)ptr;
    if(!state.tab || state.tab.slot==NSNotFound || !state.manager.canRedo)return false;
    state.tab.slot=index;
    [state.manager redo];
    return state.tab.slot==NSNotFound;
}
bool wb_project_undo_launch(void *ptr,NSUInteger windowID) {
    WBProjectUndo *state=(__bridge WBProjectUndo *)ptr;
    if(!state.tab || state.tab.slot==NSNotFound || state.window.slot!=windowID || !state.manager.canUndo)return false;
    [state.manager undo];
    state.tab=nil;
    return state.window.slot==NSNotFound;
}
NSUInteger wb_project_redo_launch(void *ptr) {
    WBProjectUndo *state=(__bridge WBProjectUndo *)ptr;
    if(state.tab || state.window.slot!=NSNotFound || !state.manager.canRedo)return NSNotFound;
    [state.manager redo];
    return state.window.slot;
}
void wb_release_project_undo(void *ptr) {
    (void)CFBridgingRelease(ptr);
}

// Only the reopened terminal may inherit the native responder history.
// A new edit branches the shared window history, including this responder.
static __weak NSWindow *wbHistoryOwner;
static char wbReopenedManager;
void wb_branch_window_history(void) {
    NSWindow *w=wbHistoryOwner;
    if(w)objc_setAssociatedObject(w,&wbReopenedManager,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    wbHistoryOwner=nil;
}
void wb_attach_project_history(void *ptr,void *host) {
    WBProjectUndo *state=(__bridge WBProjectUndo *)ptr;
    NSWindow *w=[(__bridge NSView *)host window];
    if(!w || state.tab || state.window.slot==NSNotFound)return;
    wb_branch_window_history();
    // Ownership of New Window is back in Rust (including its timer).
    // Preserve AppKit's own remaining redo groups, without any PTY target.
    [state.manager removeAllActionsWithTarget:state.window];
    objc_setAssociatedObject(w,&wbReopenedManager,state.manager,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    wbHistoryOwner=w;
}
static NSUndoManager *wbReopenedHistory(NSWindow *w) {
    if(!w || w!=wbHistoryOwner || w.attachedSheet ||
       ![w.firstResponder isKindOfClass:WBTerminal.class])return nil;
    return objc_getAssociatedObject(w,&wbReopenedManager);
}
