// The Ghostty Metal layer is above GPUI content. Host the shield in the
// terminal view so that hit testing and clipping follow that specific pane.
extern bool wb_input_owned(void);
static bool wbShowSecure=true;
@interface WBSecureShield : NSButton
@property(nonatomic,strong) NSPopover *explanation;
@property(nonatomic,strong) CAGradientLayer *glow;
@end
@implementation WBSecureShield
- (instancetype)init {
    if(!(self=[super initWithFrame:NSMakeRect(0,0,35,35)]))return nil;
    self.bordered=NO;
    self.title=@"";
    self.wantsLayer=YES;
    self.layer.backgroundColor=NSColor.windowBackgroundColor.CGColor;
    self.layer.cornerRadius=12;
    self.layer.borderWidth=1;
    self.layer.borderColor=NSColor.grayColor.CGColor;
    self.layer.masksToBounds=YES;
    CAGradientLayer *glow=[CAGradientLayer layer];
    self.glow=glow;
    glow.type=kCAGradientLayerConic;
    glow.frame=NSInsetRect(self.bounds,-10,-10);
    glow.startPoint=CGPointMake(.5,.5);
    glow.endPoint=CGPointMake(1,.5);
    [self syncAppearance];
    CAGradientLayer *mask=[CAGradientLayer layer];
    mask.frame=glow.bounds;mask.type=kCAGradientLayerRadial;
    mask.startPoint=CGPointMake(.5,.5);mask.endPoint=CGPointMake(.955,.955);
    mask.colors=@[(id)NSColor.clearColor.CGColor,(id)NSColor.blackColor.CGColor];
    glow.mask=mask;
    [self.layer addSublayer:glow];
    CABasicAnimation *spin=[CABasicAnimation animationWithKeyPath:@"transform.rotation.z"];
    spin.toValue=@(2*M_PI);spin.duration=2;spin.repeatCount=HUGE_VALF;
    [glow addAnimation:spin forKey:@"turn"];
    CABasicAnimation *pulse=[CABasicAnimation animationWithKeyPath:@"opacity"];
    pulse.fromValue=@0.5;pulse.toValue=@1;pulse.duration=2;pulse.autoreverses=YES;pulse.repeatCount=HUGE_VALF;
    [glow addAnimation:pulse forKey:@"pulse"];
    NSImage *symbol=[NSImage imageWithSystemSymbolName:@"lock.shield.fill" accessibilityDescription:nil];
    NSImageView *icon=[NSImageView imageViewWithImage:symbol];
    icon.contentTintColor=NSColor.labelColor;
    icon.imageScaling=NSImageScaleProportionallyUpOrDown;
    icon.frame=NSInsetRect(self.bounds,5,5);
    [self addSubview:icon];
    self.accessibilityLabel=wb_english()?@"Secure Keyboard Entry":@"安全键盘输入";
    self.target=self;
    self.action=@selector(explain:);
    return self;
}
- (void)syncAppearance {
    [self.effectiveAppearance performAsCurrentDrawingAppearance:^{
        self.layer.backgroundColor=NSColor.windowBackgroundColor.CGColor;
        self.glow.colors=@[(id)NSColor.systemCyanColor.CGColor,(id)NSColor.systemBlueColor.CGColor,
            (id)NSColor.systemYellowColor.CGColor,(id)NSColor.systemBlueColor.CGColor,(id)NSColor.systemCyanColor.CGColor];
    }];
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    [self syncAppearance];
}
- (NSView *)hitTest:(NSPoint)p {return [super hitTest:p]?self:nil;}
- (BOOL)acceptsFirstResponder {return NO;}
- (void)resetCursorRects {[self addCursorRect:self.bounds cursor:NSCursor.pointingHandCursor];}
- (void)explain:(id)sender {
    if(!self.window || self.explanation.shown)return;
    NSString *text=wb_english()?
        @"Secure Input is active. Secure Input is a macOS security feature that prevents applications from reading keyboard events. This is enabled automatically whenever BASIC-R detects a password prompt in the terminal, or at all times if BASIC-R > Secure Keyboard Entry is active.":
        @"安全输入已开启。macOS 的安全输入功能可防止其他应用读取键盘事件。当 BASIC-R 在终端中检测到密码提示时，会自动开启此功能。勾选“BASIC-R > 安全键盘输入”后，此功能将始终开启。";
    NSTextField *body=[NSTextField wrappingLabelWithString:text];
    NSSize size=[body.cell cellSizeForBounds:NSMakeRect(0,0,300,CGFLOAT_MAX)];
    body.frame=NSMakeRect(16,16,300,ceil(size.height));
    NSViewController *content=[NSViewController new];
    content.view=[[NSView alloc]initWithFrame:NSMakeRect(0,0,332,ceil(size.height)+32)];
    [content.view addSubview:body];
    self.explanation=[NSPopover new];
    self.explanation.behavior=NSPopoverBehaviorTransient;
#ifdef WB_FIXTURES
    if(testing)self.explanation.animates=NO;
#endif
    self.explanation.contentViewController=content;
    [self.explanation showRelativeToRect:self.bounds ofView:self preferredEdge:NSRectEdgeMaxY];
}
@end
static WBSecureShield *wbShield;
static void wbShowShield(WBTerminal *v) {
    if(wbShield && v && wbShield.superview==v)return;
    [wbShield.explanation close];
    [wbShield removeFromSuperview];
    wbShield=nil;
    if(!v)return;
    wbShield=[WBSecureShield new];
    wbShield.translatesAutoresizingMaskIntoConstraints=NO;
    [v addSubview:wbShield];
    [NSLayoutConstraint activateConstraints:@[
        [wbShield.widthAnchor constraintEqualToConstant:35],
        [wbShield.heightAnchor constraintEqualToConstant:35],
        [wbShield.topAnchor constraintEqualToAnchor:v.topAnchor constant:10],
        [wbShield.trailingAnchor constraintEqualToAnchor:v.trailingAnchor constant:-10]]];
}
static void wbPlaceShield(WBTerminal *v,bool active,bool owned){
    wbShowShield(wbShowSecure && active && owned && v.surface && !v.hiddenOrHasHiddenAncestor?v:nil);
}
#ifdef WB_FIXTURES
bool wb_test_shield(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.window || !v.passwordInput || !wbShowSecure)return false;
    wbPlaceShield(v,true,false);
    if(wbShield)return false;
    wbPlaceShield(v,true,true);
    [v layoutSubtreeIfNeeded];
    bool shown=wbShield.superview==v && NSEqualSizes(wbShield.frame.size,NSMakeSize(35,35)) &&
        fabs(NSMaxX(v.bounds)-NSMaxX(wbShield.frame)-10)<.5 && wbShield.subviews.count>0;
    NSPoint middle=NSMakePoint(NSMidX(wbShield.frame),NSMidY(wbShield.frame));
    bool target=[wbShield hitTest:middle]==wbShield && !wbShield.acceptsFirstResponder;
    [wbShield performClick:nil];
    NSPopover *popover=wbShield.explanation;
    NSTextField *text=popover.contentViewController.view.subviews.firstObject;
    bool active=popover.shown && popover.behavior==NSPopoverBehaviorTransient &&
        [text isKindOfClass:NSTextField.class] && [text.stringValue containsString:@"BASIC-R"];
    if(!active)fprintf(stderr,"Shield state shown=%d key=%d hidden=%d occluded=%d\n",
        popover.shown,v.window.keyWindow,v.hiddenOrHasHiddenAncestor,
        !(v.window.occlusionState&NSWindowOcclusionStateVisible));
    wbPlaceShield(v,false,true);
    bool inactive=!wbShield;
    fprintf(stderr,"Shield click=%d explanation=%d dismissed=%d\n",target,active,!popover.shown);
    if(!target || !active || popover.shown)return false;
    wbShowSecure=false;
    wbPlaceShield(v,true,true);
    bool disabled=!wbShield;
    wbShowSecure=true;
    wbPlaceShield(v,true,true);
    fprintf(stderr,"Shield shown=%d inactive=%d disabled=%d\n",shown,inactive,disabled);
    return shown && inactive && disabled;
}
#endif
static void wbRefreshShield(void){
    NSResponder *r=NSApp.keyWindow.firstResponder;
    WBTerminal *v=[r isKindOfClass:WBTerminal.class]?(WBTerminal *)r:nil;
    wbPlaceShield(v,NSApp.active,wb_input_owned());
}
