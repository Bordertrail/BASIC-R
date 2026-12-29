// The terminal and GPUI share a fixed frame. The transparent scroll view owns
// only the scroll range and knob, leaving rendering and wheel events to Zig.
extern bool wb_light_background(uint32_t);
@interface WBScrollRange:NSView
@end
@implementation WBScrollRange
- (BOOL)isFlipped{return YES;}
@end
@interface WBScrollOverlay:NSScrollView
@property(nonatomic,weak) WBTerminal *terminal;
@property(nonatomic) uint64_t lastRow;
@property(nonatomic) CGFloat cell;
@property(nonatomic) BOOL dragging;
@property(nonatomic) uint32_t previousColor;
@end
@implementation WBScrollOverlay
// AppKit pushes the system preference into existing scroll views. The
// terminal grid fills its entire host and must never lose a column to that.
- (void)setScrollerStyle:(NSScrollerStyle)style {
    [super setScrollerStyle:NSScrollerStyleOverlay];
}
- (void)updateKnobAppearance {
    uint32_t color=self.terminal.surfaceBackground;
    uint32_t appearanceColor=color?color:(wbLight?1:2);
    if(appearanceColor==_previousColor)return;
    BOOL light=color?wb_light_background(color&0xffffff):wbLight;
    NSString *name=light?NSAppearanceNameAqua:NSAppearanceNameDarkAqua;
    if(![self.appearance.name isEqual:name])self.appearance=[NSAppearance appearanceNamed:name];
    _previousColor=appearanceColor;
}
- (NSView *)hitTest:(NSPoint)point {
    NSView *hit=[super hitTest:point];
    return hit && [hit isDescendantOf:self.verticalScroller]?hit:nil;
}
- (void)scrollWheel:(NSEvent *)event {[self.terminal scrollWheel:event];}
- (void)beginDrag:(NSNotification *)note {self.dragging=YES;}
- (void)sendRow:(NSNotification *)note {
    WBTerminal *v=self.terminal;
    if(!v.surface || self.cell<=0)return;
    uint64_t row=(uint64_t)MAX(0,floor(NSMinY(self.contentView.documentVisibleRect)/self.cell));
    if(row==self.lastRow)return;
    self.lastRow=row;
    NSString *action=[NSString stringWithFormat:@"scroll_to_row:%llu",row];
    ghostty_surface_binding_action(v.surface,action.UTF8String,action.length);
}
- (void)finishDrag:(NSNotification *)note {
    [self sendRow:note];
    self.dragging=NO;
}
@end
static BOOL wbScrollbarEnabled=YES;
static NSHashTable<WBTerminal *> *wbScrollOwners;
// Shrinking the height without narrowing the pane can move a search hit and all
// visible output into newly created history. Preserve the old top only
// for an otherwise empty viewport. Never move a pre-existing scrollback.
static void wbKeepFindVisible(WBTerminal *v,ghostty_action_scrollbar_s state){
    uint64_t rows=v.findResizeRows;
    if(!rows || state.len>=rows)return;
    v.findResizeRows=0;
#ifdef WB_FIXTURES
    if(testing)fprintf(stderr,"Find viewport rows=%llu len=%llu total=%llu offset=%llu\n",
        (unsigned long long)rows,(unsigned long long)state.len,(unsigned long long)state.total,(unsigned long long)state.offset);
#endif
    if(state.total!=rows || state.offset!=rows-state.len || !state.len ||
       !v.window || v.passwordInput || v.searchTotal<=0 || v.searchEnded ||
       v.scrollOverlay.dragging || NSProcessInfo.processInfo.systemUptime-v.geometryAt>1)return;
    ghostty_selection_s rect={
        .top_left={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}
    };
    ghostty_text_s text={0};
    if(!ghostty_surface_read_text(v.surface,rect,&text))return;
    BOOL empty=text.text_len==0;
    ghostty_surface_free_text(v.surface,&text);
    if(empty)ghostty_surface_binding_action(v.surface,"scroll_to_top",13);
}
static void wbUpdateScrollbar(WBTerminal *v){
    if(!v.surface || !v.window)return;
    ghostty_action_scrollbar_s state=v.scrollState;
    WBScrollOverlay *scroll=v.scrollOverlay;
    if(!wbScrollbarEnabled || !state.len || state.total<=state.len){
        scroll.hidden=YES;
        return;
    }
    if(!scroll){
        scroll=[[WBScrollOverlay alloc]initWithFrame:v.bounds];
        scroll.terminal=v;
        scroll.hasHorizontalScroller=NO;
        scroll.autohidesScrollers=NO;
        scroll.usesPredominantAxisScrolling=YES;
        scroll.scrollerStyle=NSScrollerStyleOverlay;
        scroll.hasVerticalScroller=YES;
        scroll.drawsBackground=NO;
        scroll.documentView=[[WBScrollRange alloc] initWithFrame:v.bounds];
        scroll.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
        NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
        [nc addObserver:scroll selector:@selector(beginDrag:) name:NSScrollViewWillStartLiveScrollNotification object:scroll];
        [nc addObserver:scroll selector:@selector(sendRow:) name:NSScrollViewDidLiveScrollNotification object:scroll];
        [nc addObserver:scroll selector:@selector(finishDrag:) name:NSScrollViewDidEndLiveScrollNotification object:scroll];
        v.scrollOverlay=scroll;
        [v addSubview:scroll];
    }
    [scroll updateKnobAppearance];
    if(scroll.dragging)return;
    scroll.hidden=NO;
    if(scroll.scrollerStyle!=NSScrollerStyleOverlay)scroll.scrollerStyle=NSScrollerStyleOverlay;
    CGFloat cell=ghostty_surface_size(v.surface).cell_height_px/MAX(1,v.window.backingScaleFactor);
    if(cell<=0)return;
    scroll.cell=cell;
    NSSize size=scroll.contentSize;
    size.height+=(state.total-state.len)*cell;
    if(!NSEqualSizes(scroll.documentView.frame.size,size))[scroll.documentView setFrameSize:size];
    scroll.lastRow=MIN(state.total-state.len,state.offset);
    [scroll.contentView scrollToPoint:NSMakePoint(0,cell*scroll.lastRow)];
    [scroll reflectScrolledClipView:scroll.contentView];
}
static void wbScheduleScrollbar(WBTerminal *v,ghostty_action_scrollbar_s state){
    if(!v)return;
    @synchronized(v){
        v.scrollState=state;
        if(v.scrollPending)return;
        v.scrollPending=YES;
    }
    wbPresentationBlock(^{
        @synchronized(v){v.scrollPending=NO;}
        if(!v.surface)return;
        wbKeepFindVisible(v,v.scrollState);
        if(!wbScrollOwners)wbScrollOwners=[NSHashTable weakObjectsHashTable];
        [wbScrollOwners addObject:v];
        wbUpdateScrollbar(v);
    });
}
static void wbReadScrollbar(ghostty_config_t cfg){
    const char *name=NULL;
    BOOL enabled=!ghostty_config_get(cfg,&name,"scrollbar",9) || !name || strcmp(name,"never");
    if(enabled==wbScrollbarEnabled && !wbScrollOwners)return;
    wbScrollbarEnabled=enabled;
    dispatch_async(dispatch_get_main_queue(),^{for(WBTerminal *v in wbScrollOwners)wbUpdateScrollbar(v);});
}
