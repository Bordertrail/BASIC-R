// NSView-backed GPUI controls (including NSTextInputClient and the Metal
// surface) must stay inside their own GPUIPanel. Let NSPopover do the anchor,
// arrow, clipping at screen edges and tracking. A child panel only covers the
// popover's content rectangle; it never moves a view between NSWindows.
@interface WBAnchoredPopover : NSObject <NSPopoverDelegate>
@property(weak) NSView *anchor;
@property(weak) NSWindow *panel;
@property(strong) NSPopover *popover;
@property NSRect rect;
@property NSSize size;
@property BOOL queued, above, opened;
- (void)finish;
- (void)layout;
@end
static WBAnchoredPopover *wbActivePopover;

@implementation WBAnchoredPopover
- (void)finish {
    if (wbActivePopover!=self) return;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    NSPopover *popover=self.popover;
    popover.delegate=nil;
    NSWindow *panel=self.panel;
    // Avoid re-entering GPUI while Rust is updating the owner or child.
    dispatch_async(dispatch_get_main_queue(),^{
        [panel.parentWindow removeChildWindow:panel];
        [panel orderOut:nil];
        [popover close];
    });
    wbActivePopover=nil;
}
- (void)resigned:(NSNotification *)notification {
    [self finish];
}
- (void)popoverDidClose:(NSNotification *)note {
    [self finish];
}
- (void)layout {
    if (self.queued) return;
    self.queued=YES;
    dispatch_async(dispatch_get_main_queue(),^{
        self.queued=NO;
        if(wbActivePopover!=self)return;
        NSView *anchor=self.anchor;
        NSWindow *owner=anchor.window, *panel=self.panel;
        if(!owner.visible || owner.attachedSheet || !panel){[self finish];return;}
        NSPopover *popover=self.popover;
        if(!self.opened){
            NSViewController *controller=[NSViewController new];
            controller.view=[[NSView alloc] initWithFrame:(NSRect){NSZeroPoint,self.size}];
            popover.contentViewController=controller;
            popover.contentSize=self.size;
            popover.animates=NO;
            popover.behavior=NSPopoverBehaviorApplicationDefined;
            popover.delegate=self;
            panel.hasShadow=NO;
            panel.appearance=owner.appearance;
            panel.movable=NO;
            panel.movableByWindowBackground=NO;
            panel.excludedFromWindowsMenu=YES;
            NSRectEdge edge=(self.above!=anchor.flipped)?NSRectEdgeMaxY:NSRectEdgeMinY;
            [popover showRelativeToRect:self.rect ofView:anchor preferredEdge:edge];
        }else{
            if(!NSEqualRects(popover.positioningRect,self.rect))popover.positioningRect=self.rect;
            if(!NSEqualSizes(popover.contentSize,self.size))popover.contentSize=self.size;
        }
        NSView *content=popover.contentViewController.view;
        NSWindow *frame=content.window;
        if(!popover.shown || !frame || wbActivePopover!=self){[self finish];return;}
        NSRect rect=[frame convertRectToScreen:[content convertRect:content.bounds toView:nil]];
        rect.origin=NSMakePoint(round(rect.origin.x),round(rect.origin.y));
        [panel setFrame:rect display:YES];
        if(!self.opened){
            [frame addChildWindow:panel ordered:NSWindowAbove];
            [panel makeKeyAndOrderFront:nil];
            self.opened=YES;
        }
    });
}
@end

static NSRect wbPopoverRect(NSView *anchor,const float *r){
    CGFloat y=anchor.flipped?r[1]:NSHeight(anchor.bounds)-r[1]-r[3];
    return NSMakeRect(r[0],y,r[2],r[3]);
}
bool wb_popover_show(void *parent,void *child,const float *r,bool above){
    NSView *anchor=(__bridge NSView *)parent;
    NSWindow *panel=[(__bridge NSView *)child window];
    NSRect rect=wbPopoverRect(anchor,r);
    if(!anchor.window.visible || !panel || panel==anchor.window || NSIsEmptyRect(rect))return false;
    [wbActivePopover finish];
    WBAnchoredPopover *session=[WBAnchoredPopover new];
    session.anchor=anchor;
    session.panel=panel;
    session.rect=rect;
    session.size=panel.contentView.bounds.size;
    session.above=above;
    session.popover=[NSPopover new];
    wbActivePopover=session;
    NSNotificationCenter *center=NSNotificationCenter.defaultCenter;
    [center addObserver:session selector:@selector(resigned:) name:NSApplicationDidResignActiveNotification object:NSApp];
    [center addObserver:session selector:@selector(resigned:) name:NSWindowWillCloseNotification object:anchor.window];
    [center addObserver:session selector:@selector(resigned:) name:NSWindowWillCloseNotification object:panel];
    [session layout];
    return true;
}
bool wb_popover_update(void *child,const float *r,float width,float height){
    WBAnchoredPopover *s=wbActivePopover;
    if(!s || s.panel!=[(__bridge NSView *)child window])return false;
    NSRect rect=wbPopoverRect(s.anchor,r);
    NSSize size=NSMakeSize(round(width),round(height));
    if(!s.anchor.window.visible || s.anchor.window.attachedSheet || NSIsEmptyRect(rect) ||
       (s.opened && (!s.popover.shown || !s.panel.visible))){
        [s finish];
        return false;
    }
    if(!NSEqualRects(rect,s.rect) || !NSEqualSizes(size,s.size)){
        s.rect=rect;
        s.size=size;
        [s layout];
    }
    return true;
}
void wb_popover_close(void *child){
    WBAnchoredPopover *s=wbActivePopover;
    if(s.panel==[(__bridge NSView *)child window])[s finish];
}
bool wb_popover_attached(void *parent,void *child){
    WBAnchoredPopover *s=wbActivePopover;
    NSView *content=s.popover.contentViewController.view;
    NSWindow *panel=s.panel;
    if(!s.opened || !s.popover.shown || !panel.visible || s.anchor!=(__bridge NSView *)parent ||
       panel!=[(__bridge NSView *)child window] || panel.parentWindow!=content.window)return false;
    NSRect goal=[content.window convertRectToScreen:[content convertRect:content.bounds toView:nil]];
    NSRect actual=panel.frame;
    return fabs(NSMinX(goal)-NSMinX(actual))<=1 && fabs(NSMinY(goal)-NSMinY(actual))<=1 &&
        fabs(NSWidth(goal)-NSWidth(actual))<=1 && fabs(NSHeight(goal)-NSHeight(actual))<=1;
}
static BOOL wbPopoverOutside(NSWindow *window){
    WBAnchoredPopover *s=wbActivePopover;
    if(!s || !window || window==s.panel || window==s.panel.parentWindow)return NO;
    BOOL owner=s.anchor.window==window;
    if(owner || window.canBecomeMainWindow)[s finish];
    return owner;
}
float wb_popover_title_width(const char *title){
    NSString *value=[NSString stringWithUTF8String:title];
    return [value sizeWithAttributes:@{NSFontAttributeName:(wbInterfaceFont ?: [NSFont systemFontOfSize:13])}].width;
}
