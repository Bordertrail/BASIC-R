// WBTerminal focus, geometry, occlusion and teardown. Clear the native surface before releasing Zig resources.
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)becomeFirstResponder {
    if(![super becomeFirstResponder])return NO;
    _focusedAt=NSProcessInfo.processInfo.systemUptime;
    dispatch_async(dispatch_get_main_queue(),^{wbDirectoryProxy(self);wbResizeSteps(self);wbRefreshShield();});
    wbClearNotifications(self);
    if (_surface) ghostty_surface_set_focus(_surface,true);
    if(self.window.isKeyWindow)wb_reconcile_input(NSApp.active,wbAutoSecure && self.passwordInput && _surface);
    return YES;
}
- (BOOL)resignFirstResponder {
    // Let AppKit finish the originating input method's composition. Discarding
    // the marked text here loses pinyin when a keyboard shortcut changes tabs.
    if(![super resignFirstResponder])return NO;
    _tuiSelection=NO;
    if(wbShield.superview==self)wbShowShield(nil);
    if(self.window.firstResponder==self)self.window.representedURL=nil;
    _leadSurrogate=0;
    _pendingCommandTime=0;
    [_commandPresses removeAllIndexes];
    [_hostActions removeAllObjects];
    if (_surface) ghostty_surface_set_focus(_surface,false);
    if(self.window.isKeyWindow)wb_reconcile_input(NSApp.active,false);
    return YES;
}
- (void)syncSize {
    if (!_surface || !self.window || NSIsEmptyRect(self.bounds)) return;
    if(!NSEqualSizes(_lastGeometry,self.bounds.size)){
        _tuiSelection=NO;
        ghostty_action_scrollbar_s before=self.scrollState;
        _findResizeRows=(_lastGeometry.width<=self.bounds.size.width &&
            _lastGeometry.height>self.bounds.size.height && before.len==before.total &&
            _searchTotal>0 && !_searchEnded && !_passwordInput)?before.len:0;
#ifdef WB_FIXTURES
        if(testing && getenv("WB_SERVICE_SPLITS") && _searchTotal>0)
            fprintf(stderr,"Find resize %.0fx%.0f -> %.0fx%.0f rows=%llu total=%llu protected=%d\n",
                _lastGeometry.width,_lastGeometry.height,self.bounds.size.width,self.bounds.size.height,
                (unsigned long long)before.len,(unsigned long long)before.total,_findResizeRows>0);
#endif
        _lastGeometry=self.bounds.size;
        _geometryAt=NSProcessInfo.processInfo.systemUptime;
        if(!_firstGeometryAt)_firstGeometryAt=_geometryAt;
    }
    double scale=self.window.backingScaleFactor;
    NSSize size=[self convertSizeToBacking:self.bounds.size];
    ghostty_surface_set_content_scale(_surface,scale,scale);
    ghostty_surface_set_size(_surface,round(size.width),round(size.height));
    ghostty_surface_set_display_id(_surface,[self.window.screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue]);
    if(self.hasMarkedText) [self.inputContext invalidateCharacterCoordinates];
}
- (void)setFrameSize:(NSSize)size { [super setFrameSize:size]; [self syncSize]; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; self.faceEpoch++; [self syncSize]; wbResizeSteps(self); }
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    self.dropProcess=0;
    if(testing && self.window)self.fixtureWindow=self.window;
#ifdef WB_FIXTURES
    if(wbBenchWindows && self.window){
        [wbBenchWindows addObject:self.window];
        [wbBenchTerminals addObject:self];
    }
#endif
    wbWatchDisplay(self.window);
    if(self.window)[wbTerminalViews addObject:self];
    else [wbTerminalViews removeObject:self];
    // Match native controls and the system title bar to the workspace palette.
    if (self.window && !self.window.appearance)
        self.window.appearance=wbWindowStyle();
    NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
    [nc removeObserver:self name:NSWindowDidBecomeKeyNotification object:nil];
    if(self.window)[nc addObserver:self selector:@selector(wbBecameKey:) name:NSWindowDidBecomeKeyNotification object:self.window];
    [nc removeObserver:self name:NSWindowDidChangeScreenNotification object:nil];
    if(self.window) [nc addObserver:self selector:@selector(screenChanged:) name:NSWindowDidChangeScreenNotification object:self.window];
    [nc removeObserver:self name:NSWindowDidChangeOcclusionStateNotification object:nil];
    if(self.window)[nc addObserver:self selector:@selector(visibilityChanged:) name:NSWindowDidChangeOcclusionStateNotification object:self.window];
    [self syncSize];
    [self syncVisibility];
    if(self.window && self.scrollState.total)wbUpdateScrollbar(self);
}
- (void)wbBecameKey:(NSNotification *)note { if(wbFocused(self))wbClearNotifications(self); }
- (void)screenChanged:(NSNotification *)note { [self syncSize]; }
- (void)syncVisibility {
    if(!_surface)return;
    BOOL visible=!self.paneHidden && !self.hiddenOrHasHiddenAncestor &&
        (self.window.occlusionState&NSWindowOcclusionStateVisible)!=0;
#ifdef WB_FIXTURES
    // Pixel checks need real Zig frames when the test window is occluded.
    // Never change key-window state or render a hidden tab. Normal bulk
    // and foreground runs use AppKit.
    if(self.offscreenScroll && self.window && !self.paneHidden && !self.hiddenOrHasHiddenAncestor)
        visible=YES;
#endif
    ghostty_surface_set_occlusion(_surface,visible);
}
- (void)visibilityChanged:(NSNotification *)note { [self syncVisibility]; }
- (void)viewDidHide {
    [super viewDidHide];
    if(wbShield.superview==self)wbShowShield(nil);
    if(_surface)ghostty_surface_set_occlusion(_surface,false);
}
- (void)viewDidUnhide {
    [super viewDidUnhide];
    wbRefreshShield();
    if(_surface) { [self syncSize]; [self syncVisibility]; ghostty_surface_refresh(_surface); }
}
- (void)shutdown {
    if (!_surface) return;
    wbForgetOverviewFrame(self);
    [wbTerminalViews removeObject:self];
    [self unregisterDraggedTypes];
    self.dropProcess=0;
#ifdef WB_FIXTURES
    restoreInput(self);
#endif
    if(self.clip)wb_clip_finish((__bridge void*)self,self.clip.token,false,false);
    wbClearNotifications(self);
    _axContent=nil;
    _axProgress=nil;
    wbInspectorStop(self);
    ghostty_surface_t surface=_surface;
    if(testing) fprintf(stderr,"M0 pid=%llu\n",(unsigned long long)ghostty_surface_foreground_pid(surface));
    _surface=NULL;
    wbSecureRefresh();
    ghostty_surface_free(surface);
    wb_progress((__bridge void *)self,0,-1);
    wb_keys((__bridge void *)self,0,NULL,0);
    wb_link_hover((__bridge void *)self,NULL,0);
    ++released;
}
