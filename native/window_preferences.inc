// One observer per terminal host window, independent of the number of panes.
// Project windows use this too. Quick terminal and fullscreen own their frames.
extern void wb_display_change(double frame[4],const double screen[4],const double offset[2]);
static char wbDisplayKey;
@interface WBDisplayObserver : NSObject
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic) NSPoint offset;
@end
@implementation WBDisplayObserver
- (void)record:(NSNotification *)note{
    NSWindow *w=self.window;
    if(!w.screen || wbFullState(w) || (w.styleMask&NSWindowStyleMaskFullScreen))return;
    NSRect screen=w.screen.visibleFrame;
    self.offset=NSMakePoint(NSMinX(w.frame)-NSMinX(screen),NSMinY(w.frame)-NSMinY(screen));
}
- (void)changed:(NSNotification *)note{
    NSWindow *w=self.window;
    if(!w.visible || !w.delegate || w==wbQuick || w.sheetParent || w.miniaturized || !w.screen ||
       wbFullState(w) || (w.styleMask&NSWindowStyleMaskFullScreen))return;
    NSRect frame=w.frame,screen=w.screen.visibleFrame;
    double rect[]={frame.origin.x,frame.origin.y,frame.size.width,frame.size.height};
    double bounds[]={screen.origin.x,screen.origin.y,screen.size.width,screen.size.height};
    double prior[]={self.offset.x,self.offset.y};
    wb_display_change(rect,bounds,prior);
    NSRect result=NSMakeRect(rect[0],rect[1],rect[2],rect[3]);
    if(!NSEqualRects(result,frame))[w setFrame:result display:YES];
    [self record:nil];
}
@end
static void wbWatchDisplay(NSWindow *window){
    if(!window || window==wbQuick || window.sheetParent || objc_getAssociatedObject(window,&wbDisplayKey))return;
    WBDisplayObserver *watch=[WBDisplayObserver new];
    watch.window=window;
    objc_setAssociatedObject(window,&wbDisplayKey,watch,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [watch record:nil];
    NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
    for(NSString *name in @[NSWindowDidResizeNotification,NSWindowDidMoveNotification])
        [nc addObserver:watch selector:@selector(record:) name:name object:window];
    [nc addObserver:watch selector:@selector(changed:) name:NSApplicationDidChangeScreenParametersNotification object:nil];
}

// Ordinary terminal windows only. Do not change a restored group's frame,
// the project window's GPUI chrome or the quick terminal's presentation.
typedef NS_ENUM(uint8_t, WBTitleStyle) {
    WBTitleNative, WBTitleTransparent, WBTitleTabs, WBTitleHidden, WBTitleBorderless
};
static char wbPrefKey;
static NSPoint wbNextCascade;
static BOOL wbCascadeAfterFrame;
static NSArray<NSNumber *> *wbPrefLastFrame;
static BOOL wbPrefPersist(){
    return !testing && [NSBundle.mainBundle.bundleIdentifier isEqual:@"dev.rustworkbench.app"];
}
static NSArray<NSNumber *> *wbPriorFrame(){
    NSArray *values=wbPrefPersist()?[NSUserDefaults.standardUserDefaults arrayForKey:@"NSWindowLastPosition"]:wbPrefLastFrame;
    if(values.count!=2 && values.count!=4)return nil;
    for(id value in values)if(![value isKindOfClass:NSNumber.class] || !isfinite([value doubleValue]))return nil;
    return values;
}
static void wbFitTitleField(NSTextField *field,NSFont *font);
static NSView *wbPrefView(NSView *root,NSString *name);
static NSString *const wbInlineTabsIdentifier=@"dev.rustworkbench.app.inlineTabs";
static NSString *const wbToolbarTitleIdentifier=@"dev.rustworkbench.app.title";
@interface WBToolbarTitle : NSTextField
@end
@implementation WBToolbarTitle
- (void)drawRect:(NSRect)dirty{
    if(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26){
        [super drawRect:dirty];return;
    }
    // CenteredDynamicLabel aligns the baseline a point above the midpoint.
    NSAttributedString *text=self.attributedStringValue;
    CGFloat height=text.size.height;
    if(!text.length || height<=0){[super drawRect:dirty];return;}
    [text drawInRect:NSMakeRect(NSMinX(self.bounds),NSMidY(self.bounds)-height/2-1,NSWidth(self.bounds),height)];
}
// Let a titlebar double-click reach AppKit.
- (NSView *)hitTest:(NSPoint)point{return nil;}
@end
@class WBWindowPreferences;
static void wbApplyPreferences(NSWindow *w,WBWindowPreferences *prefs);
@interface WBWindowPreferences : NSObject<NSToolbarDelegate>
@property(nonatomic) WBTitleStyle style;
@property(nonatomic) int16_t x,y;
@property(nonatomic) BOOL fixed,placed,configured,pending,hadFont,fitting;
@property(nonatomic) uint64_t revision;
@property(nonatomic) uint32_t rgb;
@property(nonatomic) BOOL key,full,opaque,firstTab,selectedTab;
@property(nonatomic,weak) CALayer *tintedTab;
@property(nonatomic,strong) id originalTint,appliedTint;
@property(nonatomic) BOOL started,main;
@property(nonatomic) NSRect frame;
@property(nonatomic,copy) NSArray<NSNumber *> *prior;
@property(nonatomic) NSSize size;
@property(nonatomic) NSUInteger count;
@property(nonatomic,copy) NSString *title;
@property(nonatomic,strong) NSFont *font;
@property(nonatomic,weak) NSView *bar;
@property(nonatomic,weak) NSWindow *owner;
@property(nonatomic,weak) NSView *tabClip;
@property(nonatomic,weak) NSView *dragHandle,*buttonsBackdrop,*overflow;
@property(nonatomic,strong) NSTextField *toolbarTitle;
@property(nonatomic,copy) NSArray<NSLayoutConstraint *> *tabConstraints;
@end
// AppKit reuses tab layers when selecting, regrouping and reloading
// appearance. Release only a tint we still own, preserving a newer system
// color (including a nil background). No tab view is kept alive here.
static void wbTintActiveTab(WBWindowPreferences *prefs,CALayer *next,CGColorRef color){
    CALayer *previous=prefs.tintedTab;
    CGColorRef original=(__bridge CGColorRef)prefs.originalTint;
    CGColorRef imposed=(__bridge CGColorRef)prefs.appliedTint;
    BOOL owns=imposed && previous.backgroundColor && CGColorEqualToColor(previous.backgroundColor,imposed);
    if(previous!=next && owns)previous.backgroundColor=original;
    if(!next || !color){
        prefs.tintedTab=nil;
        prefs.originalTint=nil;
        prefs.appliedTint=nil;
        return;
    }
    if(previous!=next || !owns)prefs.originalTint=(__bridge id)next.backgroundColor;
    prefs.tintedTab=next;
    prefs.appliedTint=(__bridge id)color;
    if(!next.backgroundColor || !CGColorEqualToColor(next.backgroundColor,color))next.backgroundColor=color;
}
@implementation WBWindowPreferences
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)toolbar{
    return @[wbToolbarTitleIdentifier,NSToolbarFlexibleSpaceItemIdentifier];
}
- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)toolbar{
    return @[NSToolbarFlexibleSpaceItemIdentifier,wbToolbarTitleIdentifier,NSToolbarFlexibleSpaceItemIdentifier];
}
- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSToolbarItemIdentifier)identifier willBeInsertedIntoToolbar:(BOOL)insert{
    if(![identifier isEqual:wbToolbarTitleIdentifier])return nil;
    NSToolbarItem *item=[[NSToolbarItem alloc] initWithItemIdentifier:identifier];
    NSTextField *label=[WBToolbarTitle labelWithString:self.owner.title.length?self.owner.title:@" "];
    label.alignment=NSTextAlignmentCenter;
    label.lineBreakMode=NSLineBreakByTruncatingTail;
    label.maximumNumberOfLines=1;
    label.translatesAutoresizingMaskIntoConstraints=NO;
    [label setContentHuggingPriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    [label setContentCompressionResistancePriority:NSLayoutPriorityDefaultHigh forOrientation:NSLayoutConstraintOrientationHorizontal];
    [label.heightAnchor constraintEqualToConstant:22].active=YES;
    item.view=label;
    item.visibilityPriority=NSToolbarItemVisibilityPriorityUser;
    item.bordered=NO;
    item.enabled=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion<26;
    self.toolbarTitle=label;
    return item;
}
// Called by GPUI only on windows opting into macos-titlebar-style=tabs,
// before the accessory is installed. Never change an installed attribute.
- (BOOL)wbPrepareTabs:(NSTitlebarAccessoryViewController *)accessory{
    NSWindow *w=self.owner;
    if(!w || self.style!=WBTitleTabs || w==wbQuick || !(w.styleMask&NSWindowStyleMaskTitled))return NO;
    if(accessory.identifier){
        if(![accessory.identifier isEqual:wbInlineTabsIdentifier])return NO;
    }else{
        // When joining a group, AppKit initially puts an empty NSView at
        // the bottom and moves the actual NSTabBar there when selected.
        NSView *view=accessory.view;
        BOOL empty=accessory.layoutAttribute==NSLayoutAttributeBottom &&
            [view.className isEqual:@"NSView"] && !view.subviews.count;
        if(!empty && !wbPrefView(view,@"NSTabBar"))return NO;
        accessory.identifier=wbInlineTabsIdentifier;
    }
    accessory.layoutAttribute=NSLayoutAttributeRight;
    w.titleVisibility=NSWindowTitleHidden;
    dispatch_async(dispatch_get_main_queue(),^{
        if(w.delegate && [w.titlebarAccessoryViewControllers containsObject:accessory])wbApplyPreferences(w,self);
    });
    return YES;
}
- (void)closing:(NSNotification *)event{
    wbTintActiveTab(self,nil,NULL);
    NSWindow *key=NSApp.keyWindow;
    if(!key || !objc_getAssociatedObject(key,&wbPrefKey) || wbFullState(key) ||
       (key.styleMask&NSWindowStyleMaskFullScreen))return;
    // Defer computing the next offset on the new window. Calling
    // cascadeTopLeftFromPoint: on a snapped key window can move it on macOS 15.
    wbNextCascade=NSMakePoint(NSMinX(key.frame),NSMaxY(key.frame));
    wbCascadeAfterFrame=key!=event.object;
}
- (void)fitTitle:(NSNotification *)event{
    NSTextField *field=event.object;
    if(self.fitting || !self.font || field.superview!=self.bar)return;
    self.fitting=YES;
    wbFitTitleField(field,self.font);
    self.fitting=NO;
}
@end
static WBWindowPreferences *wbPref(NSWindow *w){
    return w ? objc_getAssociatedObject(w,&wbPrefKey) : nil;
}
static void wbStoreWindowFrame(NSRect frame){
    NSArray *values=@[@(NSMinX(frame)),@(NSMinY(frame)),@(NSWidth(frame)),@(NSHeight(frame))];
    if(wbPrefPersist())[NSUserDefaults.standardUserDefaults setObject:values forKey:@"NSWindowLastPosition"];
    else wbPrefLastFrame=values;
}
static void wbRememberFrame(NSWindow *w,WBWindowPreferences *prefs){
    if(!w.visible || w.miniaturized || w.inLiveResize || wbFullState(w) ||
       (w.styleMask&NSWindowStyleMaskFullScreen))return;
    NSRect frame=w.frame;
    BOOL main=w.mainWindow;
    BOOL save=(main && !prefs.main) || !NSEqualRects(frame,prefs.frame);
    prefs.main=main;
    prefs.frame=frame;
    if(!save || NSIsEmptyRect(frame))return;
    wbStoreWindowFrame(frame);
}
static void wbCascadeOrdinary(NSWindow *w){
    BOOL others=NO;
    for(NSWindow *other in NSApp.windows){
        if(other!=w && other.delegate && wbPref(other)){others=YES;break;}
    }
    NSPoint next=others?wbNextCascade:NSZeroPoint;
    if(others && wbCascadeAfterFrame)next=[w cascadeTopLeftFromPoint:next];
    wbNextCascade=[w cascadeTopLeftFromPoint:next];
    wbCascadeAfterFrame=NO;
}
static NSView *wbPrefView(NSView *root, NSString *name){
    if(!root)return nil;
    if([root.className isEqual:name])return root;
    for(NSView *view in root.subviews){
        NSView *found=wbPrefView(view,name);
        if(found)return found;
    }
    return nil;
}
static NSView *wbPrefContainer(NSWindow *window){
    NSWindow *owner=window;
    if(window.styleMask&NSWindowStyleMaskFullScreen){
        for(NSWindow *child in NSApp.windows){
            if(child.parentWindow==window && [child.className isEqual:@"NSToolbarFullScreenWindow"]){
                owner=child;
                break;
            }
        }
    }
    return wbPrefView(owner.contentView.superview,@"NSTitlebarContainerView");
}
static uint8_t wbReadPreferenceValues(ghostty_config_t config,const char **decoration,const char **style,int16_t *position){
    *decoration="auto";
    *style="transparent";
    if(!config)return 0;
    ghostty_config_get(config,decoration,"window-decoration",strlen("window-decoration"));
    ghostty_config_get(config,style,"macos-titlebar-style",strlen("macos-titlebar-style"));
    if(!*decoration)*decoration="auto";
    if(!*style)*style="transparent";
    uint8_t mask=0;
    if(ghostty_config_get(config,position,"window-position-x",strlen("window-position-x")))mask|=1;
    if(ghostty_config_get(config,position+1,"window-position-y",strlen("window-position-y")))mask|=2;
    return mask;
}
uint8_t wb_pref_read(const char **decoration,const char **style,int16_t *position){
    return wbReadPreferenceValues(NSThread.isMainThread?wbBaseConfig:NULL,decoration,style,position);
}
#ifdef WB_FIXTURES
// Invoked only from an isolated child test process, without NSApplication,
// a runtime app, a window, a surface, or the user's default configuration.
bool wb_pref_config_test(const char *file){
    static char name[]="basic-r-window-preferences-test";
    static char *args[]={name,NULL};
    if(engine || wbBaseConfig || ghostty_init(1,args)!=GHOSTTY_SUCCESS)return false;
    ghostty_config_t config=ghostty_config_new();
    if(!config)return false;
    const char *decoration,*style,*font=NULL;
    int16_t position[2]={0};
    uint8_t missing=wbReadPreferenceValues(config,&decoration,&style,position);
    bool ok=!missing && !strcmp(decoration,"auto") && !strcmp(style,"transparent");
    ghostty_config_load_file(config,file);
    uint8_t mask=wbReadPreferenceValues(config,&decoration,&style,position);
    ok=ok && !ghostty_config_diagnostics_count(config) && mask==3 && position[0]==-128 && position[1]==0
        && !strcmp(decoration,"none") && !strcmp(style,"tabs")
        && ghostty_config_get(config,&font,"window-title-font-family",strlen("window-title-font-family"))
        && font && !strcmp(font,"Menlo");
    ghostty_config_free(config);
    WBWindowPreferences *prefs=[WBWindowPreferences new];
    CALayer *a=[CALayer layer],*b=[CALayer layer];
    CGColorRef base=CGColorCreateGenericRGB(.75,.5,.25,1);
    CGColorRef dark=CGColorCreateGenericRGB(.01,.01,.01,.9);
    CGColorRef darker=CGColorCreateGenericRGB(.003,.003,.003,1);
    a.backgroundColor=base;
    wbTintActiveTab(prefs,a,dark);
    wbTintActiveTab(prefs,a,darker);
    ok=ok && CGColorEqualToColor(a.backgroundColor,darker);
    wbTintActiveTab(prefs,b,dark);
    ok=ok && CGColorEqualToColor(a.backgroundColor,base) && CGColorEqualToColor(b.backgroundColor,dark);
    wbTintActiveTab(prefs,nil,NULL);
    ok=ok && !b.backgroundColor;
    wbTintActiveTab(prefs,b,dark);
    b.backgroundColor=base;
    wbTintActiveTab(prefs,nil,NULL);
    ok=ok && CGColorEqualToColor(b.backgroundColor,base);
    CGColorRelease(base);
    CGColorRelease(dark);
    CGColorRelease(darker);
    return ok;
}
#endif
static void wbPrefHide(NSWindow *w){
    if(w.styleMask&NSWindowStyleMaskFullScreen)return;
    w.titleVisibility=NSWindowTitleHidden;
    w.titlebarAppearsTransparent=YES;
    for(NSWindowButton button=NSWindowCloseButton;button<=NSWindowZoomButton;button++)
        [w standardWindowButton:button].hidden=YES;
    wbPrefContainer(w).hidden=YES;
    if(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=27)
        wbPrefView(w.contentView.superview,@"NSScrollPocket").hidden=YES;
}

static void wbPrepareTitlebarTabs(NSWindow *window){
    // Keep the native AppKit tab strip for dragging, keyboard and VoiceOver.
    window.toolbarStyle=NSWindowToolbarStyleUnifiedCompact;
    window.titleVisibility=NSWindowTitleHidden;
    window.titlebarSeparatorStyle=NSTitlebarSeparatorStyleNone;
    window.titlebarAppearsTransparent=YES;
    if(!window.toolbar){
        NSToolbar *toolbar=[[NSToolbar alloc] initWithIdentifier:@"dev.rustworkbench.app.terminal.toolbar"];
        toolbar.allowsUserCustomization=NO;
        toolbar.delegate=wbPref(window);
        toolbar.centeredItemIdentifiers=[NSSet setWithObject:wbToolbarTitleIdentifier];
        window.toolbar=toolbar;
    }
}
// Ventura through Sequoia leave no titlebar drag target when the native bar
// spans the whole window. BASIC reserves the top twelve points for moving it.
@interface WBTabDragHandle : NSView
@end
@implementation WBTabDragHandle
- (void)resetCursorRects{[self addCursorRect:self.bounds cursor:NSCursor.openHandCursor];}
- (void)mouseDown:(NSEvent *)event{
    if(event.type!=NSEventTypeLeftMouseDown || event.clickCount!=1){[super mouseDown:event];return;}
    [NSCursor.closedHandCursor push];
    [self.window performWindowDragWithEvent:event];
    [NSCursor pop];
}
- (BOOL)isAccessibilityElement{return NO;}
@end
@interface WBTabBackdrop : NSView
@end
@implementation WBTabBackdrop
- (NSView *)hitTest:(NSPoint)point{return nil;}
- (BOOL)isAccessibilityElement{return NO;}
@end
static CGFloat wbTitleLuminance(uint32_t rgb){
    return (.299*((rgb>>16)&255)+.587*((rgb>>8)&255)+.114*(rgb&255))/255.;
}
static NSView *wbTabBackground(NSView *node){
    if([node.identifier isEqual:@"_backgroundView"])return node;
    for(NSView *child in node.subviews){
        NSView *match=wbTabBackground(child);
        if(match)return match;
    }
    return nil;
}
static void wbHideBarSeparators(NSView *node){
    for(NSView *child in node.subviews){
        if([child.className isEqual:@"NSTitlebarSeparatorView"])child.hidden=YES;
        else wbHideBarSeparators(child);
    }
}
static NSColor *wbButtonsShade(uint32_t rgb){
    NSColor *color=wbRGB(rgb);
    CGFloat r=color.redComponent,g=color.greenComponent,b=color.blueComponent;
    if(wbTitleLuminance(rgb)<=0.5)return [NSColor colorWithWhite:0 alpha:0.45];
    // Match the light appearance's plus-darker blend with 95% white.
    return [NSColor colorWithSRGBRed:MAX(0,r-.05) green:MAX(0,g-.05) blue:MAX(0,b-.05) alpha:1];
}
static void wbLayoutTitlebarTabs(NSWindow *w,NSView *bar,WBWindowPreferences *prefs){
    BOOL grouped=w.tabbedWindows.count>1;
    w.titleVisibility=NSWindowTitleHidden;
    NSTextField *label=prefs.toolbarTitle;
    label.hidden=grouped;
    label.stringValue=w.title.length?w.title:@" ";
    label.font=prefs.font?:[NSFont titleBarFontOfSize:NSFont.systemFontSize];
    label.textColor=w.mainWindow?NSColor.labelColor:NSColor.secondaryLabelColor;
    NSView *accessory=nil;
    if(grouped){
        for(NSTitlebarAccessoryViewController *controller in w.titlebarAccessoryViewControllers){
            if([controller.identifier isEqual:wbInlineTabsIdentifier]){accessory=controller.view;break;}
        }
    }
    NSView *clip=accessory.superview;
    NSView *toolbar=wbPrefView(bar,@"NSToolbarView");
    BOOL valid=bar && clip && toolbar && [clip isDescendantOf:bar] && [toolbar isDescendantOf:bar];
    BOOL modern=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26;
    NSView *plus=wbPrefView(bar,@"NSTabBarNewTabButton");
    if(modern && valid && NSWidth(plus.bounds)>0){
        NSView *tabs=wbPrefView(accessory,@"NSTabBar");
        if(tabs && fabs(NSHeight(tabs.frame)-NSWidth(plus.bounds))>=0.5)
            [tabs setFrameSize:NSMakeSize(NSWidth(tabs.frame),NSWidth(plus.bounds))];
    }else if(!modern){
        wbHideBarSeparators(bar.superview);
        wbPrefView(plus,@"NSImageView").alphaValue=w.keyWindow?1:0.5;
    }
    BOOL reuse=valid && prefs.tabClip==clip && prefs.tabConstraints.firstObject.active &&
       prefs.tabConstraints.firstObject.secondItem==toolbar;
    if(!modern && valid && prefs.buttonsBackdrop){
        prefs.buttonsBackdrop.hidden=w.tabbedWindows.firstObject==w;
        prefs.buttonsBackdrop.layer.backgroundColor=wbButtonsShade(prefs.rgb).CGColor;
    }
    if(reuse)return;
    if(prefs.tabConstraints){
        [NSLayoutConstraint deactivateConstraints:prefs.tabConstraints];
        prefs.tabConstraints=nil;
        prefs.tabClip=nil;
        [prefs.buttonsBackdrop removeFromSuperview];
        [prefs.dragHandle removeFromSuperview];
    }
    if(!valid)return;
    BOOL buttons=NO;
    for(NSWindowButton i=NSWindowCloseButton;i<=NSWindowZoomButton;i++){
        NSButton *button=[w standardWindowButton:i];
        if(button && !button.hidden)buttons=YES;
    }
    CGFloat inset=buttons?(modern?70:78):0;
    if(!modern && bar.superview){
        NSView *handle=[WBTabDragHandle new];
        [bar.superview addSubview:handle];
        handle.translatesAutoresizingMaskIntoConstraints=NO;
        [NSLayoutConstraint activateConstraints:@[
            [handle.leftAnchor constraintEqualToAnchor:toolbar.leftAnchor],
            [handle.rightAnchor constraintEqualToAnchor:toolbar.rightAnchor],
            [handle.topAnchor constraintEqualToAnchor:toolbar.topAnchor],
            [handle.heightAnchor constraintEqualToConstant:12]
        ]];
        prefs.dragHandle=handle;
        if(buttons){
            NSView *backdrop=[WBTabBackdrop new];
            [bar addSubview:backdrop positioned:NSWindowBelow relativeTo:nil];
            backdrop.translatesAutoresizingMaskIntoConstraints=NO;
            [NSLayoutConstraint activateConstraints:@[
                [backdrop.leftAnchor constraintEqualToAnchor:toolbar.leftAnchor],
                [backdrop.widthAnchor constraintEqualToConstant:inset],
                [backdrop.topAnchor constraintEqualToAnchor:toolbar.topAnchor],
                [backdrop.heightAnchor constraintEqualToAnchor:toolbar.heightAnchor]
            ]];
            backdrop.wantsLayer=YES;
            backdrop.layer.backgroundColor=wbButtonsShade(prefs.rgb).CGColor;
            backdrop.hidden=w.tabbedWindows.firstObject==w;
            prefs.buttonsBackdrop=backdrop;
        }
    }
    clip.translatesAutoresizingMaskIntoConstraints=NO;
    accessory.translatesAutoresizingMaskIntoConstraints=NO;
    NSArray<NSLayoutConstraint *> *constraints=@[
        [clip.leftAnchor constraintEqualToAnchor:toolbar.leftAnchor constant:inset],
        [clip.rightAnchor constraintEqualToAnchor:toolbar.rightAnchor],
        [clip.topAnchor constraintEqualToAnchor:toolbar.topAnchor constant:modern?2:0],
        [clip.heightAnchor constraintEqualToAnchor:toolbar.heightAnchor],
        [accessory.leftAnchor constraintEqualToAnchor:clip.leftAnchor],
        [accessory.rightAnchor constraintEqualToAnchor:clip.rightAnchor],
        [accessory.topAnchor constraintEqualToAnchor:clip.topAnchor],
        [accessory.heightAnchor constraintEqualToAnchor:clip.heightAnchor]
    ];
    // The system must be able to detach and resize a tab during a drag.
    for(NSLayoutConstraint *constraint in constraints)constraint.priority=NSLayoutPriorityRequired-1;
    [NSLayoutConstraint activateConstraints:constraints];
    prefs.tabClip=clip;
    prefs.tabConstraints=constraints;
    prefs.overflow=wbPrefView(toolbar,@"NSToolbarClippedItemsIndicatorViewer");
    prefs.overflow.hidden=YES;
    clip.needsLayout=YES;
    accessory.needsLayout=YES;
}
bool wb_pref_prepare(void *ptr,uint8_t style,bool fixed,int16_t x,int16_t y,NSInteger parent){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w || w==wbQuick)return false;
    wbWatchDisplay(w);
    WBWindowPreferences *prefs=wbPref(w);
    if(!prefs){
        prefs=[WBWindowPreferences new];
        prefs.style=style;
        prefs.fixed=fixed;
        prefs.x=x;
        prefs.y=y;
        prefs.prior=wbPriorFrame();
        objc_setAssociatedObject(w,&wbPrefKey,prefs,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        if(style==WBTitleTabs){
            prefs.owner=w;
            objc_setAssociatedObject(w,(__bridge void *)WBWindowPreferences.class,prefs,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        [NSNotificationCenter.defaultCenter addObserver:prefs selector:@selector(closing:) name:NSWindowWillCloseNotification object:w];
        if(style==WBTitleHidden || style==WBTitleBorderless)w.tabbingMode=NSWindowTabbingModeDisallowed;
        // A styleMask or toolbar change may synchronously call GPUI's resize
        // delegate. Wait until the initial window construction borrow ends.
        dispatch_async(dispatch_get_main_queue(),^{
            if(!w.delegate || !w.contentView || w==wbQuick || (w.styleMask&NSWindowStyleMaskFullScreen))return;
            switch(prefs.style){
                case WBTitleNative: break;
                case WBTitleTransparent:
                    w.titlebarAppearsTransparent=YES;
                    break;
                case WBTitleTabs:
                    wbPrepareTitlebarTabs(w);
                    break;
                case WBTitleHidden:
                    w.styleMask|=NSWindowStyleMaskFullSizeContentView;
                    wbPrefHide(w);
                    break;
                case WBTitleBorderless:
                    w.styleMask&=~NSWindowStyleMaskTitled;
                    break;
            }
        });
    }
    WBWindowPreferences *other=parent>0?wbPref([NSApp windowWithWindowNumber:parent]):nil;
    return !other || (other.style!=WBTitleHidden && other.style!=WBTitleBorderless);
}
typedef struct {
    double screen[4],frame[4],minimum[2],saved[4];
} WBPlacement;
void wb_pref_place(void *ptr,void (*compute)(int16_t,int16_t,bool,bool,WBPlacement *)){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBWindowPreferences *prefs=wbPref(w);
    if(!prefs || prefs.started || w==wbQuick)return;
    prefs.started=YES;
    uint32_t width=0,height=0;
    bool maximize=false;
    if(wbBaseConfig){
        ghostty_config_get(wbBaseConfig,&width,"window-width",strlen("window-width"));
        ghostty_config_get(wbBaseConfig,&height,"window-height",strlen("window-height"));
        ghostty_config_get(wbBaseConfig,&maximize,"maximize",strlen("maximize"));
    }
    dispatch_async(dispatch_get_main_queue(),^{
        if(!w.delegate || w.attachedSheet || w.sheetParent || w.tabbedWindows.count>1 || wbFullState(w) ||
           (w.styleMask&NSWindowStyleMaskFullScreen))return;
        NSScreen *screen=w.screen?:NSScreen.screens.firstObject;
        if(!screen)return;
        NSRect vf=screen.visibleFrame;
        WBPlacement values={
            .screen={NSMinX(vf),NSMinY(vf),NSWidth(vf),NSHeight(vf)},
            .frame={NSMinX(w.frame),NSMinY(w.frame),NSWidth(w.frame),NSHeight(w.frame)},
            .minimum={w.minSize.width,w.minSize.height},
            .saved={NAN,NAN,NAN,NAN}
        };
        for(NSUInteger i=0;i<prefs.prior.count;i++)values.saved[i]=prefs.prior[i].doubleValue;
        compute(prefs.x,prefs.y,prefs.fixed,!maximize && !(width && height),&values);
        NSRect frame=NSMakeRect(values.frame[0],values.frame[1],values.frame[2],values.frame[3]);
        if(!NSEqualRects(frame,w.frame))[w setFrame:frame display:YES];
        prefs.placed=prefs.fixed;
        if(!prefs.fixed && !maximize)wbCascadeOrdinary(w);
        wbRememberFrame(w,prefs);
    });
}

static NSFont *wbPrefConfiguredFont(uint64_t revision){
    static NSFont *configured;
    static uint64_t previous;
    static BOOL initialized;
    if(!initialized || previous!=revision){
        NSString *name=wbBaseConfig?wbQuickString("window-title-font-family"):nil;
        configured=name.length?[NSFont fontWithName:name size:NSFont.systemFontSize]:nil;
        previous=revision;
        initialized=YES;
    }
    return configured;
}
const char *wb_pref_family(uint64_t revision){
    return wbPrefConfiguredFont(revision).familyName.UTF8String;
}
// GPUI's AppKit title is laid out with the system font even on macOS 15.
// Keep the title's original midpoint and leave room for the traffic lights.
// AppKit may reset this frame again on window resize or a fullscreen transition.
static void wbFitTitleField(NSTextField *field,NSFont *font){
    NSView *bar=field.superview;
    NSRect old=field.frame;
    if(!bar || NSIsEmptyRect(old))return;
    NSSize available=NSInsetRect(bar.bounds,52,0).size;
    if(available.width<=0)return;
    NSSize fitting=[field sizeThatFits:available];
    CGFloat width=[field.stringValue sizeWithAttributes:@{NSFontAttributeName:font}].width;
    NSRect frame=old;
    frame.size.width=MIN(available.width,ceil(MAX(fitting.width,width+6)));
    frame.size.height=MIN(available.height,ceil(fitting.height*1.1));
    if(NSIsEmptyRect(frame) || NSEqualSizes(frame.size,old.size))return;
    frame.origin.x=NSMidX(old)-NSWidth(frame)/2;
    frame.origin.y=NSMidY(old)-NSHeight(frame)/2;
    [field setFrame:frame];
}
static void wbApplyTitleFont(NSWindow *w,NSView *bar,WBWindowPreferences *prefs){
    NSFont *font=prefs.font;
    if(font || prefs.hadFont){
        NSColor *color=w.keyWindow?NSColor.labelColor:NSColor.secondaryLabelColor;
        NSAttributedString *title=font?[[NSAttributedString alloc] initWithString:w.title
            attributes:@{NSFontAttributeName:font,NSForegroundColorAttributeName:color}]:nil;
        if(title?![title isEqual:w.tab.attributedTitle]:w.tab.attributedTitle!=nil)
            w.tab.attributedTitle=title;
        NSNotificationCenter *notifications=NSNotificationCenter.defaultCenter;
        [notifications removeObserver:prefs name:NSViewFrameDidChangeNotification object:nil];
        for(NSView *child in bar.subviews){
            if(![child isKindOfClass:NSTextField.class])continue;
            NSTextField *field=(NSTextField *)child;
            field.font=font?:[NSFont titleBarFontOfSize:NSFont.systemFontSize];
            if(font){
                wbFitTitleField(field,font);
                field.postsFrameChangedNotifications=YES;
                [notifications addObserver:prefs selector:@selector(fitTitle:) name:NSViewFrameDidChangeNotification object:field];
            }
        }
    }
    prefs.hadFont=font!=nil;
    WBTabStyle *tab=wbTabStyle(w);
    if(tab){
        NSFont *label=font?[NSFont fontWithDescriptor:font.fontDescriptor size:MAX(8,font.pointSize-2)]:
            [NSFont systemFontOfSize:NSFont.smallSystemFontSize];
        if(label)tab.label.font=label;
    }
}
static void wbApplyPreferences(NSWindow *w,WBWindowPreferences *prefs){
    // Non-native fullscreen temporarily removes the titlebar. AppKit cannot
    // install titlebar accessories on an untitled window.
    if(prefs.style==WBTitleBorderless || !(w.styleMask&NSWindowStyleMaskTitled))return;
    if(prefs.style==WBTitleHidden){wbPrefHide(w);return;}
    NSView *container=wbPrefContainer(w);
    NSView *bar=wbPrefView(container,@"NSTitlebarView");
    prefs.bar=bar;
    if(prefs.style==WBTitleTransparent || prefs.style==WBTitleTabs){
        double opacity=1;
        if(!w.opaque && !prefs.full && wbBaseConfig)
            ghostty_config_get(wbBaseConfig,&opacity,"background-opacity",strlen("background-opacity"));
        NSColor *background=[wbRGB(prefs.rgb) colorWithAlphaComponent:MIN(1,MAX(0.001,opacity))];
        BOOL modern=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26;
        int16_t blur=0;
        if(modern && wbBaseConfig && ghostty_config_get(wbBaseConfig,&blur,"background-blur",strlen("background-blur")) &&
           (blur==-1 || blur==-2))background=NSColor.clearColor;
        NSView *target=modern?bar:container;
        target.wantsLayer=YES;
        target.layer.backgroundColor=background.CGColor;
        if(modern){
            wbPrefView(container,@"NSTitlebarBackgroundView").hidden=YES;
            if(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=27){
                __weak NSView *current=container;
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW,50*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
                    wbPrefView(current,@"NSSubduedGlassEffectView").subviews.firstObject.alphaValue=0.5;
                });
            }
        }else{
            wbPrefView(container,@"NSVisualEffectView").hidden=YES;
            CALayer *selected=nil;
            if(prefs.style==WBTitleTabs && w.tabGroup.tabBarVisible && w.tabGroup.selectedWindow==w &&
               wbTitleLuminance(prefs.rgb)<0.05){
                NSView *strip=wbPrefView(container,@"NSTabButton").superview;
                selected=wbTabBackground(strip.subviews.lastObject).layer;
            }
            wbTintActiveTab(prefs,selected,background.CGColor);
            if(selected)target.layer.backgroundColor=([background highlightWithLevel:0.14]?:background).CGColor;
        }
        w.titlebarAppearsTransparent=YES;
    }
    if(prefs.style==WBTitleTabs)wbLayoutTitlebarTabs(w,bar,prefs);
    wbApplyTitleFont(w,bar,prefs);
}
void wb_pref_sync(void *ptr,void *focused,void *first,uint64_t revision,const char *family,uint8_t size){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBWindowPreferences *prefs=wbPref(w);
    if(!prefs || w==wbQuick)return;
    wbRememberFrame(w,prefs);
    if(prefs.style==WBTitleBorderless)return;
    if(!(w.styleMask&NSWindowStyleMaskTitled)){
        wbTintActiveTab(prefs,nil,NULL);
        prefs.configured=NO;
        return;
    }
    // On Sequoia the compact toolbar can recreate the overflow chevrons
    // after laying out a hidden title item, including after a tab switch.
    if(prefs.style==WBTitleTabs && w.visible && prefs.tabClip &&
       NSProcessInfo.processInfo.operatingSystemVersion.majorVersion<26){
        NSView *indicator=prefs.overflow;
        if(!indicator.superview){
            indicator=wbPrefView(prefs.bar,@"NSToolbarClippedItemsIndicatorViewer");
            prefs.overflow=indicator;
        }
        if(indicator && !indicator.hidden)dispatch_async(dispatch_get_main_queue(),^{
            if(w.delegate && prefs.tabClip && indicator==prefs.overflow)indicator.hidden=YES;
        });
    }
    WBTerminal *terminal=(__bridge WBTerminal *)focused;
    WBTerminal *fallback=(__bridge WBTerminal *)first;
    if(terminal!=fallback && terminal.window==w && fallback.window==w){
        NSRect a=[terminal convertRect:terminal.bounds toView:w.contentView];
        NSRect b=[fallback convertRect:fallback.bounds toView:w.contentView];
        if(w.contentView.isFlipped?NSMinY(a)>NSMinY(b)+1:NSMaxY(a)<NSMaxY(b)-1)focused=first;
    }
    uint32_t rgb=wb_surface_bg(focused);
    BOOL full=(w.styleMask&NSWindowStyleMaskFullScreen)!=0;
    if(!prefs.configured || prefs.revision!=revision){
        NSFont *base=wbPrefConfiguredFont(revision);
        prefs.font=(family || size)?wb_choose_font(family,size,base?:[NSFont titleBarFontOfSize:NSFont.systemFontSize]):base;
        prefs.configured=YES;
        prefs.revision=revision;
    }else if(prefs.rgb==rgb && prefs.full==full && prefs.key==w.keyWindow &&
             prefs.firstTab==(w.tabbedWindows.firstObject==w) &&
             prefs.selectedTab==(w.tabGroup.selectedWindow==w) &&
             prefs.opaque==w.opaque && prefs.count==w.tabbedWindows.count &&
             NSEqualSizes(prefs.size,w.frame.size) && [prefs.title isEqual:w.title] &&
             (prefs.bar || !w.visible || prefs.style==WBTitleHidden))return;
    prefs.rgb=rgb;
    prefs.full=full;
    prefs.key=w.keyWindow;
    prefs.opaque=w.opaque;
    prefs.firstTab=w.tabbedWindows.firstObject==w;
    prefs.selectedTab=w.tabGroup.selectedWindow==w;
    prefs.count=w.tabbedWindows.count;
    prefs.title=w.title;
    prefs.size=w.frame.size;
    if(prefs.pending)return;
    prefs.pending=YES;
    dispatch_async(dispatch_get_main_queue(),^{
        prefs.pending=NO;
        if(w.delegate && w.contentView && w!=wbQuick)wbApplyPreferences(w,prefs);
    });
}

#ifdef WB_FIXTURES
// Inspect the actual AppKit controls, independent of the Rust placement and
// configuration code. Never synthesize a click outside this fixture's sheet.
static BOOL wbPrefAlertText(NSView *root, NSString *text){
    if([root isKindOfClass:NSTextField.class] && [[(NSTextField *)root stringValue] isEqual:text])return YES;
    for(NSView *child in root.subviews)if(wbPrefAlertText(child,text))return YES;
    return NO;
}
bool wb_pref_test_alert(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSWindow *sheet=w.attachedSheet;
    if(!testing || !sheet || sheet.sheetParent!=w)return false;
    BOOL full=getenv("WB_FULLSCREEN_TEST")!=NULL;
    if(!full && ((!getenv("WB_STYLE_TEST") && !getenv("WB_STYLE_LAYOUT")) || wbPref(w).style!=WBTitleBorderless))return false;
    BOOL english=wbPrefAlertText(sheet.contentView,full?@"Cannot Create New Tab":@"Tabs are disabled") &&
        wbPrefAlertText(sheet.contentView,full?@"New tabs are unsupported while in non-native fullscreen. Exit fullscreen and try again.":@"Enable window decorations to use tabs");
    BOOL chinese=wbPrefAlertText(sheet.contentView,full?@"无法新建标签页":@"标签页已停用") &&
        wbPrefAlertText(sheet.contentView,full?@"非原生全屏模式不支持新建标签页，请退出全屏后重试。":@"启用窗口装饰以使用标签页");
    fprintf(stderr,"Window disabled alert en=%d zh=%d fullscreen=%d\n",english,chinese,full);
    if(!english && !chinese)return false;
    dispatch_async(dispatch_get_main_queue(),^{
        if(w.attachedSheet==sheet)[w endSheet:sheet returnCode:NSAlertFirstButtonReturn];
    });
    return true;
}
static bool wbPrefTestFont(NSFont *font,NSString *family,CGFloat size){
    return font && [font.familyName isEqual:family] && fabs(font.pointSize-size)<0.01;
}
bool wb_pref_test_window(void *ptr,void *pane,uint8_t style,bool fixed,int16_t x,int16_t y,
                         const char *family,uint8_t points,bool grouped,bool glass,bool cascade){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBTerminal *terminal=(__bridge WBTerminal *)pane;
    WBWindowPreferences *prefs=wbPref(w);
    if(!testing || (!getenv("WB_STYLE_TEST") && !getenv("WB_STYLE_LAYOUT")) || !w || !prefs || !terminal.surface || w==wbQuick || w.attachedSheet)return false;
    BOOL selected=!grouped || w.tabGroup.selectedWindow==w;
    BOOL attached=objc_getAssociatedObject(w,&wbDisplayKey)!=nil && (!selected || (w.visible && terminal.window==w && !terminal.hiddenOrHasHiddenAncestor && !NSIsEmptyRect(terminal.bounds)));
    BOOL position=(prefs.fixed==fixed && prefs.placed==fixed);
    NSRect frame=w.frame;
    if(fixed){
        NSRect screen=w.screen.visibleFrame;
        CGFloat left=NSMinX(frame)-NSMinX(screen);
        CGFloat top=NSMaxY(screen)-NSMaxY(frame);
        CGFloat expectedLeft=MIN(MAX(0,x),NSWidth(screen)-NSWidth(frame));
        CGFloat expectedTop=MAX(0,MIN(y,NSHeight(screen)-NSHeight(frame)));
        position=position && w.screen && fabs(left-expectedLeft)<=1 && fabs(top-expectedTop)<=1;
        fprintf(stderr,"Window offset actual=%.1f,%.1f expected=%.1f,%.1f size=%.1fx%.1f\n",
            left,top,expectedLeft,expectedTop,NSWidth(frame),NSHeight(frame));
    }else if(style==WBTitleHidden){
        BOOL restored=prefs.prior.count==4 &&
            fabs(NSWidth(frame)-prefs.prior[2].doubleValue)<=1 &&
            fabs(NSHeight(frame)-prefs.prior[3].doubleValue)<=1;
        BOOL offset=NO;
        for(NSWindow *other in NSApp.windows){
            if(other!=w && other.visible && wbPref(other).style==WBTitleHidden)
                offset=!NSEqualPoints(other.frame.origin,w.frame.origin);
        }
        position=position && restored && (!cascade || offset);
        fprintf(stderr,"Window restored=%d cascade=%d frame=%s\n",restored,offset,NSStringFromRect(frame).UTF8String);
    }
    BOOL titled=(w.styleMask&NSWindowStyleMaskTitled)!=0;
    BOOL fullSize=(w.styleMask&NSWindowStyleMaskFullSizeContentView)!=0;
    BOOL buttons=YES;
    for(NSWindowButton button=NSWindowCloseButton;button<=NSWindowZoomButton;button++){
        NSButton *control=[w standardWindowButton:button];
        if(!control || control.hidden)buttons=NO;
        if(style==WBTitleHidden && control && !control.hidden)return false;
    }
    NSView *container=wbPrefContainer(w);
    NSView *bar=wbPrefView(container,@"NSTitlebarView");
    BOOL appearance=NO;
    switch(style){
        case WBTitleNative:
            appearance=titled && !fullSize && !w.titlebarAppearsTransparent && w.titleVisibility==NSWindowTitleVisible && buttons;
            break;
        case WBTitleTransparent:{
            BOOL modern=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26;
            CGColorRef actual=(modern?bar:container).layer.backgroundColor;
            NSColor *color=actual?[NSColor colorWithCGColor:actual]:nil;
            uint32_t rgb=color?wbPackedColor(color):UINT32_MAX;
            int16_t blur=0;
            if(wbBaseConfig)ghostty_config_get(wbBaseConfig,&blur,"background-blur",strlen("background-blur"));
            BOOL tint=glass && modern?(actual && CGColorGetAlpha(actual)==0):rgb==0x1d3751;
            appearance=titled && !fullSize && w.titlebarAppearsTransparent && w.titleVisibility==NSWindowTitleVisible &&
                buttons && tint && blur==(glass?-1:0) && wb_surface_bg(pane)==0x1d3751;
            fprintf(stderr,"Window transparent titlebar=%06x surface=%06x blur=%d modern=%d\n",rgb,wb_surface_bg(pane),blur,modern);
            break;
        }
        case WBTitleHidden:
            appearance=titled && fullSize && w.titleVisibility==NSWindowTitleHidden && w.titlebarAppearsTransparent &&
                (!container || container.hidden) && w.tabbingMode==NSWindowTabbingModeDisallowed;
            break;
        case WBTitleBorderless:
            appearance=!titled && !fullSize && w.tabbingMode==NSWindowTabbingModeDisallowed;
            break;
        case WBTitleTabs:
            appearance=titled && w.toolbar && w.toolbarStyle==NSWindowToolbarStyleUnifiedCompact &&
                (!selected || (w.titlebarAppearsTransparent && w.titleVisibility==NSWindowTitleHidden && prefs.toolbarTitle.hidden==grouped));
            if(!grouped){
                NSTextField *label=prefs.toolbarTitle;
                NSRect area=[label convertRect:label.bounds toView:nil];
                BOOL centered=label && !label.hiddenOrHasHiddenAncestor && [label.stringValue isEqual:w.title] &&
                    fabs(NSMidX(area)-NSWidth(frame)/2)<=2 && NSWidth(area)>=[label.attributedStringValue size].width-1;
                fprintf(stderr,"Window single title centered=%d area=%s width=%.1f\n",centered,NSStringFromRect(area).UTF8String,NSWidth(frame));
                appearance=appearance && centered && !prefs.dragHandle.superview && !prefs.buttonsBackdrop.superview;
            }
            if(grouped && selected){
                appearance=appearance && wbFixtureTabAvailability(w);
                NSView *tabs=wbPrefView(container,@"NSTabBar");
                NSButton *zoom=[w standardWindowButton:NSWindowZoomButton];
                NSRect strip=[tabs convertRect:tabs.bounds toView:nil];
                NSRect button=[zoom convertRect:zoom.bounds toView:nil];
                BOOL inlineTabs=tabs && zoom && !tabs.hiddenOrHasHiddenAncestor &&
                    NSMinX(strip)>=NSMaxX(button) && NSWidth(strip)>=NSWidth(frame)-128 &&
                    fabs(NSMidY(strip)-NSMidY(button))<=6;
                fprintf(stderr,"Window inline tabs=%d strip=%s zoom=%s clip=%s\n",inlineTabs,
                    NSStringFromRect(strip).UTF8String,NSStringFromRect(button).UTF8String,
                    NSStringFromRect(prefs.tabClip.frame).UTF8String);
                appearance=appearance && inlineTabs;
                if(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion<26){
                    NSView *host=container.superview;
                    NSPoint drag=NSMakePoint(NSMidX(strip),NSMaxY(strip)-6);
                    NSPoint label=NSMakePoint(NSMinX(strip)+NSWidth(strip)*0.25,NSMidY(strip));
                    NSPoint dot=NSMakePoint(NSMidX(button),NSMidY(button));
                    NSView *handle=[container hitTest:[host convertPoint:drag fromView:nil]];
                    NSView *tab=[container hitTest:[host convertPoint:label fromView:nil]];
                    NSView *control=[container hitTest:[host convertPoint:dot fromView:nil]];
                    BOOL shade=prefs.buttonsBackdrop && prefs.buttonsBackdrop.hidden==(w.tabbedWindows.firstObject==w);
                    BOOL hits=handle && handle==prefs.dragHandle && [tab isDescendantOf:tabs] && [control isDescendantOf:zoom];
                    NSView *overflow=wbPrefView(bar,@"NSToolbarClippedItemsIndicatorViewer");
                    BOOL clear=!overflow || overflow.hiddenOrHasHiddenAncestor;
                    fprintf(stderr,"Window toolbar hit=%d drag=%s label=%s button=%s shade=%d clear=%d\n",hits,handle.className.UTF8String?:"none",
                        tab.className.UTF8String?:"none",control.className.UTF8String?:"none",shade,clear);
                    appearance=appearance && hits && shade && clear;
                }
            }
            break;
    }
    BOOL group=grouped?(w.tabbedWindows.count==2 && w.tabGroup.tabBarVisible):w.tabbedWindows.count<=1;
    BOOL font=YES;
    NSString *expected=family?[NSString stringWithUTF8String:family]:nil;
    CGFloat size=points?:NSFont.systemFontSize;
    NSFont *actualFont=nil;
    if(style!=WBTitleBorderless && style!=WBTitleHidden){
        NSAttributedString *title=w.tab.attributedTitle;
        actualFont=title.length?[title attribute:NSFontAttributeName atIndex:0 effectiveRange:NULL]:nil;
        font=expected?(wbPrefTestFont(actualFont,expected,size) && [title.string isEqual:w.title]):title==nil;
        if(style==WBTitleNative){
            NSUInteger fields=0;
            NSFont *system=[NSFont titleBarFontOfSize:NSFont.systemFontSize];
            for(NSView *child in bar.subviews){
                if(![child isKindOfClass:NSTextField.class])continue;
                fields++;
                NSTextField *field=(NSTextField *)child;
                NSFont *viewFont=field.font;
                font=font && wbPrefTestFont(viewFont,expected?:system.familyName,expected?size:system.pointSize);
                CGFloat textWidth=[w.title sizeWithAttributes:@{NSFontAttributeName:viewFont?:system}].width;
                CGFloat fieldWidth=NSWidth([field.cell drawingRectForBounds:field.bounds]);
                font=font && [field.stringValue isEqual:w.title] && fieldWidth+0.5>=textWidth;
                fprintf(stderr,"Window visible title font=%s points=%.1f text=%.1f area=%.1f complete=%d\n",
                    viewFont.fontName.UTF8String,viewFont.pointSize,textWidth,fieldWidth,[field.stringValue isEqual:w.title]);
            }
            font=font && fields>0;
        }
        if(grouped && expected){
            WBTabStyle *tab=wbTabStyle(w);
            font=font && tab.label.stringValue.length && wbPrefTestFont(tab.label.font,expected,MAX(8,size-2));
        }
    }
    fprintf(stderr,"Window style=%d actual=%d attached=%d position=%d appearance=%d tabs=%lu group=%d font=%d name=%s points=%.1f titled=%d fullSize=%d buttons=%d transparent=%d\n",
        style,prefs.style,attached,position,appearance,w.tabbedWindows.count,group,font,actualFont.fontName.UTF8String?:"system",
        actualFont.pointSize,titled,fullSize,buttons,w.titlebarAppearsTransparent);
    return prefs.style==style && attached && position && appearance && group && font;
}
#endif
