// The surface owns the Zig inspector. This view borrows it only while attached
// to the same terminal, even if GPUI retains the native view for another frame.
#import <MetalKit/MetalKit.h>
@interface WBInspector : MTKView <MTKViewDelegate,NSTextInputClient>
@property(nonatomic,weak) WBTerminal *terminal;
@property(nonatomic) ghostty_inspector_t inspector;
@property(nonatomic,strong) id<MTLCommandQueue> commands;
@property(nonatomic,strong) NSTrackingArea *area;
@property(nonatomic,copy) NSString *marked;
@property(nonatomic) CGFloat scale;
@property(nonatomic) NSUInteger frames;
@end
static void wbInspectorStop(WBTerminal *t){
    WBInspector *view=t.inspectorView;
    if(!view)return;
    view.paused=YES;
    view.delegate=nil;
    view.inspector=NULL;
    t.inspectorView=nil;
    if(t.surface)ghostty_inspector_free(t.surface);
}
static BOOL wbInspectorModifier(unsigned short code,ghostty_input_mods_e mods,ghostty_input_action_e *action){
    ghostty_input_mods_e mask;
    switch(code){
        case kVK_CapsLock:mask=GHOSTTY_MODS_CAPS;break;
        case kVK_Shift:case kVK_RightShift:mask=GHOSTTY_MODS_SHIFT;break;
        case kVK_Control:case kVK_RightControl:mask=GHOSTTY_MODS_CTRL;break;
        case kVK_Option:case kVK_RightOption:mask=GHOSTTY_MODS_ALT;break;
        case kVK_Command:case kVK_RightCommand:mask=GHOSTTY_MODS_SUPER;break;
        default:return NO;
    }
    *action=(mods&mask)?GHOSTTY_ACTION_PRESS:GHOSTTY_ACTION_RELEASE;
    return YES;
}
@implementation WBInspector
- (BOOL)acceptsFirstResponder{return YES;}
- (BOOL)becomeFirstResponder{if(_inspector)ghostty_inspector_set_focus(_inspector,true);return YES;}
- (BOOL)resignFirstResponder{if(_inspector)ghostty_inspector_set_focus(_inspector,false);return YES;}
- (void)syncPause{
    self.paused=!_inspector || !self.window || self.hiddenOrHasHiddenAncestor ||
                !(self.window.occlusionState & NSWindowOcclusionStateVisible);
}
- (void)occlusionChanged:(NSNotification *)sender{[self syncPause];}
- (void)viewDidHide{[super viewDidHide];[self syncPause];}
- (void)viewDidUnhide{[super viewDidUnhide];[self syncPause];}
- (void)viewWillMoveToWindow:(NSWindow *)window{
    [NSNotificationCenter.defaultCenter removeObserver:self name:NSWindowDidChangeOcclusionStateNotification object:self.window];
    [super viewWillMoveToWindow:window];
}
- (void)viewDidMoveToWindow{
    [super viewDidMoveToWindow];
    if(self.window){
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(occlusionChanged:)
            name:NSWindowDidChangeOcclusionStateNotification object:self.window];
        [self mtkView:self drawableSizeWillChange:self.drawableSize];
    }
    [self syncPause];
}
- (void)viewDidChangeBackingProperties{
    [super viewDidChangeBackingProperties];
    if(self.window)[self mtkView:self drawableSizeWillChange:self.drawableSize];
}
- (void)mtkView:(MTKView *)view drawableSizeWillChange:(CGSize)size{
    if(!_inspector||size.width<=0||size.height<=0)return;
    CGFloat scale=self.window.backingScaleFactor ?: 1;
    if(scale!=_scale){ghostty_inspector_set_content_scale(_inspector,scale,scale);_scale=scale;}
    ghostty_inspector_set_size(_inspector,size.width,size.height);
}
- (void)drawInMTKView:(MTKView *)view{
    if(!_inspector||!self.window||self.hiddenOrHasHiddenAncestor||!_terminal.surface)return;
    if(!(self.window.occlusionState&NSWindowOcclusionStateVisible) && !testing)return;
    MTLRenderPassDescriptor *pass=view.currentRenderPassDescriptor;
    id<CAMetalDrawable> drawable=view.currentDrawable;
    id<MTLCommandBuffer> buffer=[_commands commandBuffer];
    if(!pass||!drawable||!buffer)return;
    // The embedded Zig backend consumes +1 references to both parameters.
    ghostty_inspector_metal_render(_inspector,(__bridge_retained void *)buffer,(__bridge_retained void *)pass);
    [buffer presentDrawable:drawable];
    [buffer commit];
#ifdef WB_FIXTURES
    if(testing && !_frames){
        [buffer waitUntilCompleted];
        if(buffer.status!=MTLCommandBufferStatusCompleted)return;
    }
#endif
    _frames++;
}
- (void)updateTrackingAreas{
    [super updateTrackingAreas];
    if(_area)[self removeTrackingArea:_area];
    _area=[[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved|NSTrackingActiveAlways|NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_area];
}
- (void)mouseMoved:(NSEvent *)e{
    NSPoint p=[self convertPoint:e.locationInWindow fromView:nil];
    if(_inspector)ghostty_inspector_mouse_pos(_inspector,p.x,self.bounds.size.height-p.y);
}
- (void)mouseDragged:(NSEvent *)e{[self mouseMoved:e];}
- (void)rightMouseDragged:(NSEvent *)e{[self mouseMoved:e];}
- (void)button:(NSEvent *)e down:(BOOL)down{
    if(down)[self.window makeFirstResponder:self];
    [self mouseMoved:e];
    if(_inspector)ghostty_inspector_mouse_button(_inspector,down?GHOSTTY_MOUSE_PRESS:GHOSTTY_MOUSE_RELEASE,e.buttonNumber==1?GHOSTTY_MOUSE_RIGHT:GHOSTTY_MOUSE_LEFT,mods(e));
}
- (void)mouseDown:(NSEvent *)e{[self button:e down:YES];}
- (void)mouseUp:(NSEvent *)e{[self button:e down:NO];}
- (void)rightMouseDown:(NSEvent *)e{[self button:e down:YES];}
- (void)rightMouseUp:(NSEvent *)e{[self button:e down:NO];}
- (void)scrollWheel:(NSEvent *)e{
    if(_inspector)ghostty_inspector_mouse_scroll(_inspector,e.scrollingDeltaX,e.scrollingDeltaY,wbScrollFlags(e.hasPreciseScrollingDeltas,e.momentumPhase));
}
- (void)sendKey:(NSEvent *)e action:(ghostty_input_action_e)action{
    ghostty_input_key_e key=wbMacKey(e.keyCode);
    if(_inspector && key!=GHOSTTY_KEY_UNIDENTIFIED)
        ghostty_inspector_key(_inspector,action,key,mods(e));
}
- (void)keyDown:(NSEvent *)e{
    if(!_inspector)return;
    [self sendKey:e action:e.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS];
    [self interpretKeyEvents:@[e]];
}
- (void)keyUp:(NSEvent *)e{[self sendKey:e action:GHOSTTY_ACTION_RELEASE];}
- (void)flagsChanged:(NSEvent *)e{
    ghostty_input_action_e action;
    if(wbInspectorModifier(e.keyCode,mods(e),&action))[self sendKey:e action:action];
}
- (void)doCommandBySelector:(SEL)selector{}
- (BOOL)hasMarkedText{return _marked.length>0;}
- (NSRange)markedRange{return self.hasMarkedText?NSMakeRange(0,_marked.length):NSMakeRange(NSNotFound,0);}
- (NSRange)selectedRange{return NSMakeRange(NSNotFound,0);}
- (void)setMarkedText:(id)value selectedRange:(NSRange)selection replacementRange:(NSRange)replacement{_marked=plain(value);}
- (void)unmarkText{_marked=nil;}
- (NSArray *)validAttributesForMarkedText{return @[];}
- (NSAttributedString *)attributedSubstringForProposedRange:(NSRange)range actualRange:(NSRangePointer)out{return nil;}
- (NSUInteger)characterIndexForPoint:(NSPoint)point{return NSNotFound;}
- (NSRect)firstRectForCharacterRange:(NSRange)range actualRange:(NSRangePointer)out{
    if(!self.window)return NSZeroRect;
    return [self.window convertRectToScreen:[self convertRect:NSZeroRect toView:nil]];
}
- (void)insertText:(id)value replacementRange:(NSRange)replacement{
    _marked=nil;
    NSString *text=plain(value);
    if(_inspector && text.length)ghostty_inspector_text(_inspector,text.UTF8String);
}
@end

void *wb_inspector_open(void *ptr){
    WBTerminal *t=(__bridge WBTerminal *)ptr;
    if(!t.surface||t.inspectorView)return NULL;
    id<MTLDevice> device=MTLCreateSystemDefaultDevice();
    id<MTLCommandQueue> queue=[device newCommandQueue];
    if(!queue)return NULL;
    WBInspector *v=[[WBInspector alloc] initWithFrame:NSMakeRect(0,0,480,240) device:device];
    if(!v)return NULL;
    ghostty_inspector_t inspector=ghostty_surface_inspector(t.surface);
    if(!inspector)return NULL;
    if(!ghostty_inspector_metal_init(inspector,(__bridge_retained void *)device)){
        ghostty_inspector_free(t.surface);
        return NULL;
    }
    t.inspectorView=v;
    v.terminal=t;
    v.inspector=inspector;
    v.commands=queue;
    v.paused=YES;
    v.preferredFramesPerSecond=30;
    v.clearColor=MTLClearColorMake(40./255,44./255,52./255,1);
    v.delegate=v;
    [v mtkView:v drawableSizeWillChange:v.drawableSize];
    return (__bridge_retained void *)v;
}
void wb_inspector_close(void *ptr){
    WBInspector *v=(__bridge WBInspector *)ptr;
    if(v.terminal.inspectorView==v)wbInspectorStop(v.terminal);
}
int wb_inspector_request(void *ptr){
    WBTerminal *t=(__bridge WBTerminal *)ptr;
    int value=t.inspectorRequest;
    t.inspectorRequest=0;
    return value;
}
#ifdef WB_FIXTURES
static BOOL wbInspectEvents(WBInspector *v){
    if(!v.inspector || !v.window || v.window.firstResponder!=v)return NO;
    int count=0;
    for(int i=0;i<128;i++)if(wbMacKey(i)!=GHOSTTY_KEY_UNIDENTIFIED)count++;
    BOOL keys=count==117 && wbMacKey(kVK_ANSI_A)==GHOSTTY_KEY_A &&
        wbMacKey(kVK_ANSI_Quote)==GHOSTTY_KEY_QUOTE && wbMacKey(kVK_F19)==GHOSTTY_KEY_F19 &&
        wbMacKey(kVK_JIS_Yen)==GHOSTTY_KEY_INTL_YEN && wbMacKey(kVK_ANSI_KeypadEnter)==GHOSTTY_KEY_NUMPAD_ENTER &&
        wbMacKey(kVK_ForwardDelete)==GHOSTTY_KEY_DELETE && wbMacKey(0xffff)==GHOSTTY_KEY_UNIDENTIFIED;
    const struct { unsigned short code; NSEventModifierFlags mask; } cases[]={
        {kVK_Shift,NSEventModifierFlagShift},{kVK_RightShift,NSEventModifierFlagShift},
        {kVK_Command,NSEventModifierFlagCommand},{kVK_RightCommand,NSEventModifierFlagCommand},
        {kVK_Option,NSEventModifierFlagOption},{kVK_RightOption,NSEventModifierFlagOption},
        {kVK_Control,NSEventModifierFlagControl},{kVK_RightControl,NSEventModifierFlagControl},
        {kVK_CapsLock,NSEventModifierFlagCapsLock}
    };
    ghostty_input_action_e action;
    BOOL flags=!wbInspectorModifier(kVK_ANSI_A,GHOSTTY_MODS_CTRL,&action);
    for(int i=0;i<9;i++){
        for(int j=1;j>=0;j--){
            NSEvent *event=[NSEvent keyEventWithType:NSEventTypeFlagsChanged location:NSZeroPoint
                modifierFlags:j?cases[i].mask:0 timestamp:0 windowNumber:v.window.windowNumber
                context:nil characters:@"" charactersIgnoringModifiers:@"" isARepeat:NO keyCode:cases[i].code];
            flags=flags && event && wbInspectorModifier(event.keyCode,mods(event),&action) &&
                action==(j?GHOSTTY_ACTION_PRESS:GHOSTTY_ACTION_RELEASE) &&
                wbMacKey(event.keyCode)!=GHOSTTY_KEY_UNIDENTIFIED;
            if(event)[v flagsChanged:event];
        }
    }
    BOOL wheel=wbScrollFlags(YES,NSEventPhaseChanged)==7 && wbScrollFlags(NO,NSEventPhaseCancelled)==10;
    [v setMarkedText:[[NSAttributedString alloc] initWithString:@"拼音😃e\u0301"]
        selectedRange:NSMakeRange(6,0) replacementRange:NSMakeRange(NSNotFound,0)];
    NSRect origin=[v firstRectForCharacterRange:NSMakeRange(0,6) actualRange:nil];
    NSPoint pos=[v convertPoint:[v.window convertPointFromScreen:origin.origin] fromView:nil];
    BOOL ime=v.hasMarkedText && NSEqualRanges(v.markedRange,NSMakeRange(0,6)) && fabs(pos.x)<1 && fabs(pos.y)<1;
    [v unmarkText];
    ime=ime && !v.hasMarkedText;
    BOOL paused=v.paused;
    v.hidden=YES;
    BOOL hidden=v.paused;
    v.hidden=NO;
    hidden=hidden && v.paused==paused;
    if(v.window.firstResponder!=v)[v.window makeFirstResponder:v];
    fprintf(stderr,"Inspector keys=%d flags=%d wheel=%d marked=%d hidden=%d\n",keys,flags,wheel,ime,hidden);
    return keys && flags && wheel && ime && hidden;
}
bool wb_inspector_drawn(void *ptr){
    WBInspector *v=(__bridge WBInspector *)ptr;
    if(!v.frames)[v draw];
    if(!v.frames)[v drawInMTKView:v];
    fprintf(stderr,"Inspector frames=%lu mounted=%d focus=%d size=%.0fx%.0f\n",v.frames,v.window!=nil,v.window.firstResponder==v,v.drawableSize.width,v.drawableSize.height);
    return v.frames && wbInspectEvents(v) && v.window.firstResponder==v;
}
#endif
