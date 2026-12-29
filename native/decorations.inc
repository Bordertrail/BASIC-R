static char wbDecoratedWindow;
static void wbDirectoryProxy(WBTerminal *v) {
    NSWindow *w=v.window;
    if(!w || w==wbQuick || w.firstResponder!=v)return;
    NSString *path=v.reportedDirectory;
    if([wbQuickString("macos-titlebar-proxy-icon") isEqual:@"hidden"])path=nil;
    w.representedURL=path.isAbsolutePath?[NSURL fileURLWithPath:path isDirectory:YES]:nil;
}

static void wbResizeSteps(WBTerminal *v) {
    NSWindow *w=v.window;
    if(!w || w==wbQuick || w.firstResponder!=v || !v.surface)return;
    bool enabled=false;
    const char *key="window-step-resize";
    ghostty_config_get(wbBaseConfig,&enabled,key,strlen(key));
    NSSize step=NSMakeSize(1,1);
    if(enabled){
        ghostty_surface_size_s size=ghostty_surface_size(v.surface);
        if(!size.cell_width_px || !size.cell_height_px)return;
        step=[v convertSizeFromBacking:NSMakeSize(size.cell_width_px,size.cell_height_px)];
    }
    if(!NSEqualSizes(w.contentResizeIncrements,step))w.contentResizeIncrements=step;
}

static void wbApplyShadow(NSWindow *window) {
    bool shadow=true;
    const char *key="macos-window-shadow";
    if(ghostty_config_get(wbBaseConfig,&shadow,key,strlen(key)) && window.hasShadow!=shadow)
        window.hasShadow=shadow;
    if([window.firstResponder isKindOfClass:WBTerminal.class])
        wbResizeSteps((WBTerminal *)window.firstResponder);
}
void wb_window_decorations(void *ptr) {
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || window==wbQuick || objc_getAssociatedObject(window,&wbDecoratedWindow))return;
    objc_setAssociatedObject(window,&wbDecoratedWindow,@YES,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    wbApplyShadow(window);
    if([wbQuickString("macos-window-buttons") isEqual:@"hidden"]){
        for(NSWindowButton b=NSWindowCloseButton;b<=NSWindowZoomButton;b++)
            [window standardWindowButton:b].hidden=YES;
    }
}
#ifdef WB_FIXTURES
bool wb_test_visibility(bool hidden){
    return testing && NSApp.activationPolicy==(hidden?NSApplicationActivationPolicyAccessory:NSApplicationActivationPolicyRegular);
}
bool wb_test_geometry(void *ptr,bool proxy,bool step) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSWindow *w=v.window;
    if(!testing || !v.surface || w.firstResponder!=v)return false;
    ghostty_surface_size_s size=ghostty_surface_size(v.surface);
    NSSize expected=step?[v convertSizeFromBacking:NSMakeSize(size.cell_width_px,size.cell_height_px)]:NSMakeSize(1,1);
    bool match=proxy?[w.representedURL.path isEqual:@"/private/tmp"]:w.representedURL==nil;
    fprintf(stderr,"Geometry proxy=%d pwd=%d step=%s expected=%s\n",match,v.reportedDirectory!=nil,NSStringFromSize(w.contentResizeIncrements).UTF8String,NSStringFromSize(expected).UTF8String);
    return v.reportedDirectory!=nil && match && NSEqualSizes(w.contentResizeIncrements,expected);
}
bool wb_test_decorations(void *ptr,bool hidden,bool shadow) {
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window || window.hasShadow!=shadow)return false;
    for(NSWindowButton b=NSWindowCloseButton;b<=NSWindowZoomButton;b++){
        NSButton *button=[window standardWindowButton:b];
        if(!button || button.hidden!=hidden)return false;
    }
    return true;
}
#endif
