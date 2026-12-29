// AppKit presentation is application-wide. Only release options acquired by
// BASIC-R, even when two different windows enter different display modes.
static char wbFullscreenKey;
static NSUInteger wbDockOwners,wbMenuOwners;
static BOOL wbAddedDock,wbAddedMenu;
static void wbAcquirePresentation(BOOL menu) {
    NSApplicationPresentationOptions flags=NSApp.presentationOptions;
    if(!wbDockOwners++){
        wbAddedDock=!(flags&(NSApplicationPresentationHideDock|NSApplicationPresentationAutoHideDock));
        if(wbAddedDock)flags|=NSApplicationPresentationAutoHideDock;
    }
    if(menu && !wbMenuOwners++){
        wbAddedMenu=!(flags&(NSApplicationPresentationHideMenuBar|NSApplicationPresentationAutoHideMenuBar));
        if(wbAddedMenu)flags|=NSApplicationPresentationAutoHideMenuBar;
    }
    if(flags!=NSApp.presentationOptions)NSApp.presentationOptions=flags;
}
static void wbReleasePresentation(BOOL menu) {
    NSApplicationPresentationOptions flags=NSApp.presentationOptions;
    if(menu && wbMenuOwners && !--wbMenuOwners && wbAddedMenu)
        flags&=~NSApplicationPresentationAutoHideMenuBar;
    if(wbDockOwners && !--wbDockOwners && wbAddedDock)
        flags&=~NSApplicationPresentationAutoHideDock;
    if(flags!=NSApp.presentationOptions)NSApp.presentationOptions=flags;
}
@interface WBFullscreenState : NSObject
@property(nonatomic) NSInteger mode;
@property(nonatomic) NSRect screenFrame,frame;
@property(nonatomic) NSWindowStyleMask mask;
@property(nonatomic,strong) NSNumber *displayID;
@property(nonatomic,strong) NSToolbar *toolbar;
@property(nonatomic) NSWindowToolbarStyle toolbarStyle;
@property(nonatomic,weak) NSWindowTabGroup *group;
@property(nonatomic) NSUInteger index;
- (void)leave:(NSWindow *)w closing:(BOOL)closing;
@end
static WBFullscreenState *wbFullState(NSWindow *w){
    return objc_getAssociatedObject(w,&wbFullscreenKey);
}
static NSRect wbFullscreenRect(NSScreen *screen,NSInteger mode){
    NSRect frame=screen.frame;
    if(mode==GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_VISIBLE_MENU)
        frame.size.height-=NSApp.mainMenu.menuBarHeight;
    else if(mode==GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_PADDED_NOTCH)
        frame.size.height-=screen.safeAreaInsets.top;
    return frame;
}
// Like ProjectWindowControls, the buttons live in the project header,
// including when AppKit removes the title mask or moves it offscreen.
static char wbProjectControlsKey;
@interface WBProjectControls : NSView
@end
@implementation WBProjectControls
- (void)minimizeProject:(NSButton *)sender { [sender.window performMiniaturize:sender]; }
- (void)zoomProject:(NSButton *)sender {
    if(NSEvent.modifierFlags&NSEventModifierFlagOption)[sender.window performZoom:sender];
    else [sender.window toggleFullScreen:sender];
}
@end
// Match Dock > Quit, including the Rust termination guard. Leave performClose:
// alone for commands that explicitly close a tab.
static void wbProjectQuitButton(NSButton *button) {
    if(button.target!=NSApp || button.action!=@selector(terminate:)){
        button.target=NSApp;
        button.action=@selector(terminate:);
    }
}
@implementation WBFullscreenState
- (void)closing:(NSNotification *)note {
    [self leave:note.object closing:YES];
}
- (void)changedScreen:(NSNotification *)note {
    NSWindow *w=note.object;
    NSNumber *identifier=w.screen.deviceDescription[@"NSScreenNumber"];
    if(!identifier || [identifier isEqual:self.displayID])return;
    dispatch_async(dispatch_get_main_queue(),^{
        if(wbFullState(w)==self)[self leave:w closing:NO];
    });
}
- (void)leave:(NSWindow *)w closing:(BOOL)closing {
    if(wbFullState(w)!=self)return;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    wbReleasePresentation(self.mode!=GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_VISIBLE_MENU);
    if(!closing){
        NSResponder *responder=w.firstResponder;
        w.styleMask=self.mask;
        w.toolbarStyle=self.toolbarStyle;
        w.toolbar=self.toolbar;
        wbRestoreUpdateAccessory(w);
        NSScreen *screen=w.screen;
        [w setFrame:screen?[w constrainFrameRect:self.frame toScreen:screen]:self.frame display:YES];
        NSArray<NSWindow *> *tabs=self.group.windows;
        if(tabs.count && self.index!=NSNotFound && ![tabs containsObject:w]){
            NSWindow *anchor=self.index?tabs[MIN(self.index-1,tabs.count-1)]:tabs.firstObject;
            if(anchor && !anchor.attachedSheet && !(anchor.styleMask&NSWindowStyleMaskFullScreen)){
                @try {
                    [anchor addTabbedWindow:w ordered:self.index?NSWindowAbove:NSWindowBelow];
                    if([anchor.tabGroup.windows containsObject:w])anchor.tabGroup.selectedWindow=w;
                } @catch(NSException *error){
                    NSLog(@"BASIC-R could not rejoin tabs after fullscreen: %@",error.name);
                }
            }
        }
        if(w!=wbQuick || (wbQuickShowing && w.keyWindow))[w makeKeyAndOrderFront:nil];
        if(responder)[w makeFirstResponder:responder];
    }
    objc_setAssociatedObject(w,&wbFullscreenKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
@end
void wb_fullscreen_project_controls(void *ptr,double headerHeight,bool restored) {
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSView *host=window.contentView;
    if(!host || window==wbQuick)return;
    WBProjectControls *group=objc_getAssociatedObject(host,&wbProjectControlsKey);
    NSWindowTitleVisibility visibility=restored?NSWindowTitleVisible:NSWindowTitleHidden;
    if(window.titleVisibility!=visibility)window.titleVisibility=visibility;
    BOOL system=restored && !wbFullState(window);
    if(group && group.hidden!=system)group.hidden=system;
    if(system){
        wbProjectQuitButton([window standardWindowButton:NSWindowCloseButton]);
        return;
    }
    if(!group){
        if([wbQuickString("macos-window-buttons") isEqual:@"hidden"])return;
        group=[[WBProjectControls alloc]initWithFrame:NSMakeRect(0,0,50,18)];
        NSWindowStyleMask mask=NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|
            NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable;
        NSWindowButton kinds[]={NSWindowCloseButton,NSWindowMiniaturizeButton,NSWindowZoomButton};
        for(int i=0;i<3;i++){
            NSButton *button=[NSWindow standardWindowButton:kinds[i] forStyleMask:mask];
            if(!button)continue;
            button.frame=NSMakeRect(i*18,2,14,14);
            if(kinds[i]==NSWindowCloseButton)wbProjectQuitButton(button);
            else {
                button.target=group;
                button.action=kinds[i]==NSWindowMiniaturizeButton?@selector(minimizeProject:):@selector(zoomProject:);
            }
            [group addSubview:button];
        }
        [host addSubview:group positioned:NSWindowAbove relativeTo:nil];
        objc_setAssociatedObject(host,&wbProjectControlsKey,group,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    CGFloat y=(headerHeight-18)/2;
    if(!host.isFlipped)y=NSHeight(host.bounds)-y-18;
    NSPoint point=NSMakePoint(13,y);
    if(!NSEqualPoints(point,group.frame.origin))[group setFrameOrigin:point];
}
// Quick terminals use an overlay on the current Space. Never turn a
// nonactivating NSPanel into an independent native fullscreen Space.
static NSRect wbQuickNormalFrame(NSWindow *w){
    WBFullscreenState *state=wbFullState(w);
    return state?state.frame:w.frame;
}
static bool wbIsFullscreen(NSWindow *w){
    return wbFullState(w)!=nil || (w.styleMask&NSWindowStyleMaskFullScreen);
}
static void wbExitQuickFullscreen(NSWindow *w){
    WBFullscreenState *state=wbFullState(w);
    if(state && w==wbQuick)[state leave:w closing:NO];
}
static void wbEnterFullscreen(NSWindow *w,NSInteger mode) {
    NSScreen *screen=w.screen;
    if(!screen || w.attachedSheet || wbFullState(w) ||
        (w.styleMask&NSWindowStyleMaskFullScreen))return;
    if(w==wbQuick){
        if(!wbQuickShowing)return;
        BOOL front=NSRunningApplication.currentApplication.active && NSApp.active;
        mode=!front?GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_VISIBLE_MENU:
            screen.safeAreaInsets.top>0?GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_PADDED_NOTCH:
            GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE;
    }
    if(mode==GHOSTTY_FULLSCREEN_NATIVE){
        w.titlebarSeparatorStyle=NSTitlebarSeparatorStyleNone;
        [w toggleFullScreen:nil];
        return;
    }
    if(mode<1 || mode>3)return;
    WBFullscreenState *state=[WBFullscreenState new];
    state.mode=mode;
    state.screenFrame=screen.frame;
    state.displayID=screen.deviceDescription[@"NSScreenNumber"];
    state.frame=w.frame;
    state.mask=w.styleMask;
    state.toolbar=w.toolbar;
    state.toolbarStyle=w.toolbarStyle;
    state.group=w.tabGroup;
    state.index=[w.tabGroup.windows indexOfObject:w];
    NSResponder *responder=w.firstResponder;
    objc_setAssociatedObject(w,&wbFullscreenKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSNotificationCenter *events=NSNotificationCenter.defaultCenter;
    [events addObserver:state selector:@selector(closing:) name:NSWindowWillCloseNotification object:w];
    [events addObserver:state selector:@selector(changedScreen:) name:NSWindowDidChangeScreenNotification object:w];
    wbAcquirePresentation(mode!=GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_VISIBLE_MENU);
    if(state.group.windows.count>1)[state.group removeWindow:w];
    w.styleMask&=~(NSWindowStyleMaskTitled|NSWindowStyleMaskResizable);
    [w makeKeyAndOrderFront:nil];
    dispatch_async(dispatch_get_main_queue(),^{
        if(wbFullState(w)!=state)return;
        [w setFrame:wbFullscreenRect(screen,mode) display:YES];
        if(responder)[w makeFirstResponder:responder];
    });
}
void wb_fullscreen(void *ptr,int mode,bool toggle) {
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w || w.attachedSheet || (w==wbQuick && (!toggle || !wbQuickShowing)))return;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!w.visible || !w.screen || w.attachedSheet || (w==wbQuick && !wbQuickShowing))return;
        WBFullscreenState *state=wbFullState(w);
        if(state){
            if(toggle)[state leave:w closing:NO];
        }else if(w.styleMask&NSWindowStyleMaskFullScreen){
            if(toggle){
                w.titlebarSeparatorStyle=NSTitlebarSeparatorStyleAutomatic;
                [w toggleFullScreen:nil];
            }
        }else wbEnterFullscreen(w,mode);
    });
}
int wb_fullscreen_saved(void *ptr,float *bounds) {
    WBFullscreenState *state=wbFullState([(__bridge NSView *)ptr window]);
    if(!state)return 0;
    if(bounds){
        bounds[0]=NSMinX(state.frame)-NSMinX(state.screenFrame);
        bounds[1]=NSMaxY(state.screenFrame)-NSMaxY(state.frame);
        bounds[2]=NSWidth(state.frame);
        bounds[3]=NSHeight(state.frame);
    }
    return (int)state.mode;
}
const char *wb_fullscreen_config(bool initial) {
    if(!wbBaseConfig)return NULL;
    const char *key=initial?"fullscreen":"macos-non-native-fullscreen";
    const char *value=NULL;
    return ghostty_config_get(wbBaseConfig,&value,key,strlen(key))?value:NULL;
}
#ifdef WB_FIXTURES
bool wb_test_fullscreen(void *ptr,void *pane,int mode){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBFullscreenState *state=wbFullState(w);
    if(!testing || !w.screen || !w.visible || !pane)return false;
    BOOL focus=w.firstResponder==(__bridge NSView *)pane;
    BOOL native=(w.styleMask&NSWindowStyleMaskFullScreen)!=0;
    BOOL match;
    if(mode<0){
        match=!native && !state && !wbDockOwners && !wbMenuOwners;
    }else if(!mode){
        match=native && !state;
    }else{
        NSRect expected=w.screen.frame;
        if(mode==2)expected.size.height-=NSApp.mainMenu.menuBarHeight;
        if(mode==3)expected.size.height-=w.screen.safeAreaInsets.top;
        match=!native && state.mode==mode && !(w.styleMask&(NSWindowStyleMaskTitled|NSWindowStyleMaskResizable)) &&
              NSEqualRects(w.frame,expected) && wbDockOwners==1 && wbMenuOwners==(mode!=2);
    }
    fprintf(stderr,"Fullscreen expected=%d native=%d mode=%ld geometry=%d focus=%d owners=%lu/%lu frame=%s\n",
            mode,native,(long)state.mode,match,focus,wbDockOwners,wbMenuOwners,NSStringFromRect(w.frame).UTF8String);
    return focus && match;
}
#endif
