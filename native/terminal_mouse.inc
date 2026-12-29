- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender{
    self.dropProcess=0;
    NSArray<NSPasteboardType> *types=sender.draggingPasteboard.types;
    if(![types containsObject:NSPasteboardTypeFileURL] && ![types containsObject:NSPasteboardTypeString])return NSDragOperationNone;
    self.dropProcess=wbDropProcess(self);
    return self.dropProcess?NSDragOperationCopy:NSDragOperationNone;
}
- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)sender{
    return self.dropProcess && self.dropProcess==wbDropProcess(self)?NSDragOperationCopy:NSDragOperationNone;
}
- (void)draggingExited:(id<NSDraggingInfo>)sender{self.dropProcess=0;}
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender{
    uint64_t pid=self.dropProcess;
    self.dropProcess=0;
    if(!pid || pid!=wbDropProcess(self))return NO;
    NSPasteboard *board=sender.draggingPasteboard;
    NSInteger before=board.changeCount;
    NSString *text=wbPasteText(board,NO);
    return board.changeCount==before && wbQueueDrop(self,pid,text);
}
// Mouse tracking belongs to the embedded view, including when the pointer
// crosses directly from one pane to another.
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if(_mouseArea)[self removeTrackingArea:_mouseArea];
    _mouseArea=[[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseEnteredAndExited|NSTrackingMouseMoved|NSTrackingInVisibleRect|NSTrackingActiveAlways owner:self userInfo:nil];
    [self addTrackingArea:_mouseArea];
}
- (void)resetCursorRects {
    [super resetCursorRects];
    [self addCursorRect:self.visibleRect cursor:_pointer ?: NSCursor.IBeamCursor];
}
- (void)mouseEntered:(NSEvent *)e {
    _inside=YES;
    [self mouseMoved:e];
}
- (void)mouseExited:(NSEvent *)e {
    _inside=NO;
    _hoverFocus=NO;
    if(_surface && !NSEvent.pressedMouseButtons)ghostty_surface_mouse_pos(_surface,-1,-1,mods(e));
}
- (void)mouseMoved:(NSEvent *)e {
    NSPoint p=[self convertPoint:e.locationInWindow fromView:nil];
    if (!_surface)return;
    WBScrollOverlay *scroll=_scrollOverlay;
    if(e.type==NSEventTypeMouseMoved && scroll && !scroll.hidden && self.window.keyWindow &&
       NSScroller.preferredScrollerStyle==NSScrollerStyleLegacy){
        NSScroller *bar=scroll.verticalScroller;
        if(bar && NSPointInRect(p,[self convertRect:bar.bounds fromView:bar]))[scroll flashScrollers];
    }
    ghostty_surface_mouse_pos(_surface,p.x,self.bounds.size.height-p.y,mods(e));
    if(e.type==NSEventTypeMouseMoved && wbFollowMouse && self.window.keyWindow && self.window.firstResponder!=self)
        _hoverFocus=YES;
}
- (void)mouseDown:(NSEvent *)e {
    _tuiSelection=NO;
    _findResizeRows=0;
    BOOL focusOnly=wbTerminalPress==e ? wbTerminalWasActive && wbTerminalResponder!=self :
        NSApp.active && self.window.keyWindow && self.window.firstResponder!=self;
    [self.window makeFirstResponder:self]; [self mouseMoved:e];
    // A project path click wins even while transferring focus to a split.
    if((self.pathPressed=projectClick(self,e)||focusOnly))return;
    _tuiPress=[self convertPoint:e.locationInWindow fromView:nil];
#ifdef WB_FIXTURES
    if(testing)self.leftPressCount++;
#endif
    if(_surface)ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_PRESS,GHOSTTY_MOUSE_LEFT,mods(e));
}
- (void)mouseDragged:(NSEvent *)e { if(!self.pathPressed)[self mouseMoved:e]; }
- (void)mouseUp:(NSEvent *)e {
    _pressureStage=0;
    if(self.pathPressed){self.pathPressed=NO;return;}
#ifdef WB_FIXTURES
    if(testing)self.leftReleaseCount++;
#endif
    [self mouseMoved:e];
    if(_surface){
        ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_RELEASE,GHOSTTY_MOUSE_LEFT,mods(e));
        ghostty_surface_mouse_pressure(_surface,0,0);
        _tuiRelease=[self convertPoint:e.locationInWindow fromView:nil];
        _tuiSelection=(e.clickCount>=2 || !NSEqualPoints(_tuiPress,_tuiRelease)) &&
            !self.passwordInput && ghostty_surface_mouse_captured(_surface);
    }
}
- (void)otherMouseDown:(NSEvent *)e {
    [self mouseMoved:e];
    if(_surface)ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_PRESS,wbAuxButton(e.buttonNumber),mods(e));
}
- (void)otherMouseUp:(NSEvent *)e {
    if(_surface)ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_RELEASE,wbAuxButton(e.buttonNumber),mods(e));
}
- (void)rightMouseDown:(NSEvent *)e {
    [self mouseMoved:e];
    if(!_surface || !ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_PRESS,GHOSTTY_MOUSE_RIGHT,mods(e)))
        [super rightMouseDown:e];
}
- (void)rightMouseUp:(NSEvent *)e {
    if(!_surface || !ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_RELEASE,GHOSTTY_MOUSE_RIGHT,mods(e)))
        [super rightMouseUp:e];
}
- (void)otherMouseDragged:(NSEvent *)e {[self mouseMoved:e];}
- (void)rightMouseDragged:(NSEvent *)e {[self mouseMoved:e];}
- (void)scrollWheel:(NSEvent *)e {
    _tuiSelection=NO;
    _findResizeRows=0;
    if(!_surface)return;
    NSPoint delta=wbScrollDelta(e.hasPreciseScrollingDeltas,e.scrollingDeltaX,e.scrollingDeltaY);
    ghostty_surface_mouse_scroll(_surface,delta.x,delta.y,wbScrollFlags(e.hasPreciseScrollingDeltas,e.momentumPhase));
}
- (void)pressureChangeWithEvent:(NSEvent *)e {
    if(!_surface)return;
    ghostty_surface_mouse_pressure(_surface,(uint32_t)e.stage,e.pressure);
    BOOL enabled=e.stage==2 && _pressureStage<2 && [NSUserDefaults.standardUserDefaults boolForKey:@"com.apple.trackpad.forceClick"];
    if(wbBeginDefinition(&_pressureStage,e.stage,enabled))[self quickLookWithEvent:e];
}
- (void)quickLookWithEvent:(NSEvent *)e {
    ghostty_text_s text={0};
    if(!_surface || !ghostty_surface_quicklook_word(_surface,&text)){[super quickLookWithEvent:e];return;}
    NSString *word=[[NSString alloc] initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding];
    NSPoint p=NSMakePoint(text.tl_px_x,NSHeight(self.bounds)-text.tl_px_y);
    ghostty_surface_free_text(_surface,&text);
    if(!word.length){[super quickLookWithEvent:e];return;}
    NSFont *font=CFBridgingRelease(ghostty_surface_quicklook_font(_surface));
    [self showDefinitionForAttributedString:[[NSAttributedString alloc] initWithString:word attributes:font?@{NSFontAttributeName:font}:nil] atPoint:p];
}
- (NSMenu *)menuForEvent:(NSEvent *)e {
    if(!_surface)return nil;
    if(e.type==NSEventTypeLeftMouseDown && (e.modifierFlags&NSEventModifierFlagControl)){
        if(ghostty_surface_mouse_captured(_surface))return nil;
        ghostty_surface_mouse_button(_surface,GHOSTTY_MOUSE_PRESS,GHOSTTY_MOUSE_RIGHT,mods(e));
    }else if(e.type!=NSEventTypeRightMouseDown)return nil;
    NSMenu *menu=[NSMenu new];
    BOOL english=wb_english();
    void (^add)(NSString *,NSString *,NSString *,NSString *)=^(NSString *title,NSString *zh,NSString *command,NSString *icon){
        NSMenuItem *item=[menu addItemWithTitle:english?title:zh action:@selector(terminalMenuAction:) keyEquivalent:@""];
        item.representedObject=command;
        item.target=self;
        if(@available(macOS 26.0,*)){
            if(icon)item.image=[NSImage imageWithSystemSymbolName:icon accessibilityDescription:item.title];
        }
        if([command isEqual:@"toggle_readonly"])item.state=self.locked?NSControlStateValueOn:NSControlStateValueOff;
    };
    if(!self.passwordInput && ghostty_surface_has_selection(_surface))add(@"Copy",@"复制",@"copy_to_clipboard",nil);
    add(@"Paste",@"粘贴",@"paste_from_clipboard",nil);
    if(self.supportsHostActions){
        [menu addItem:NSMenuItem.separatorItem];
        add(@"Split Right",@"向右分屏",@"new_split:right",@"rectangle.righthalf.inset.filled");
        add(@"Split Left",@"向左分屏",@"new_split:left",@"rectangle.leadinghalf.inset.filled");
        add(@"Split Down",@"向下分屏",@"new_split:down",@"rectangle.bottomhalf.inset.filled");
        add(@"Split Up",@"向上分屏",@"new_split:up",@"rectangle.tophalf.inset.filled");
        [menu addItem:NSMenuItem.separatorItem];
        add(@"Close Split",@"关闭分屏",@"close_surface",@"xmark.rectangle");
    }
    [menu addItem:NSMenuItem.separatorItem];
    add(@"Reset Terminal",@"重置终端",@"reset",@"arrow.trianglehead.2.clockwise");
    add(@"Toggle Terminal Inspector",@"切换终端检查器",@"inspector:toggle",@"scope");
    add(@"Terminal Read-only",@"终端只读",@"toggle_readonly",@"eye.fill");
    if(self.supportsHostActions){
        [menu addItem:NSMenuItem.separatorItem];
        add(@"Change Tab Title...",@"更改标签页标题…",@"prompt_tab_title",@"pencil.line");
        add(@"Change Terminal Title...",@"更改终端标题…",@"prompt_surface_title",nil);
    }
    return menu;
}
- (void)terminalMenuAction:(NSMenuItem *)item {
    NSString *command=item.representedObject;
    if(!_surface || (!self.window.keyWindow && self.window.firstResponder!=self) || self.window.attachedSheet || self.hiddenOrHasHiddenAncestor ||
       ![command isKindOfClass:NSString.class] || ![self.window makeFirstResponder:self])return;
    if([command isEqual:@"paste_from_clipboard"] && (self.locked || self.hasMarkedText))return;
    ghostty_surface_binding_action(_surface,command.UTF8String,command.length);
}
