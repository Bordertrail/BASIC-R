// AppKit key equivalents, composition and candidate geometry. Keep marked text on its originating terminal.
- (BOOL)sendTerminalKey:(ghostty_input_key_s)key {
    if(!_surface)return NO;
    if(_servicePane && (_exited || ghostty_surface_process_exited(_surface))){
        ghostty_binding_flags_e flags=0;
        if(!ghostty_surface_key_is_binding(_surface,key,&flags) ||
           !(flags&GHOSTTY_BINDING_FLAGS_CONSUMED) || (flags&GHOSTTY_BINDING_FLAGS_PERFORMABLE))return NO;
    }
    return ghostty_surface_key(_surface,key);
}
- (void)recordCommandPress:(NSEvent *)event {
    if(!(event.modifierFlags & NSEventModifierFlagCommand))return;
    if(!_commandPresses)_commandPresses=[NSMutableIndexSet indexSet];
    [_commandPresses addIndex:event.keyCode];
}
- (void)keyDown:(NSEvent *)e {
    _tuiSelection=NO;
    _findResizeRows=0;
    _pendingCommandTime=0;
    if(!_surface)return;
    if(_servicePane && (_exited || ghostty_surface_process_exited(_surface))){
        ghostty_input_key_s key=wbTerminalKeyEvent(e,e,e.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS);
        NSString *text=wbEventText(e);
        key.text=text.UTF8String;
        [self sendTerminalKey:key];
        return;
    }
    wbClearBell(self);
    [self recordCommandPress:e];
    NSEvent *translation=wbTranslationEvent(e,ghostty_surface_key_translation_mods(_surface,mods(e)));
    BOOL wasMarked=self.hasMarkedText;
    NSString *before=wasMarked?nil:wbInputSourceID();
    NSMutableArray<NSString *> *commits=[NSMutableArray array];
    NSMutableArray *previous=_keyCommits;
    _keyCommits=commits;
#ifdef WB_FIXTURES
    if(testing && _testCommit){
        // Replay NSTextInputClient callbacks locally. No system keyboard
        // source is selected and no key is sent to an actual input method.
        if(_testCommit.length)[self insertText:_testCommit replacementRange:NSMakeRange(NSNotFound,0)];
        else if(e.keyCode==kVK_Escape)[self unmarkText];
    }else
#endif
    [self interpretKeyEvents:@[translation]];
    _keyCommits=previous;
    if(!_surface)return;
    if(self.imeTest && (e.keyCode==24 || e.keyCode==27 || e.keyCode==53 || e.keyCode==36)){
        fprintf(stderr,"IME control=%d before=%d after=%d commits=%u\n",e.keyCode,wasMarked,self.hasMarkedText,self.commits);
    }
    if(!wasMarked){
        NSString *after=wbInputSourceID();
        if(before!=after && ![before isEqualToString:after])return;
    }
    if(self.hasMarkedText)
        ghostty_surface_preedit(_surface,_marked.UTF8String,[_marked lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    else if(wasMarked) ghostty_surface_preedit(_surface,NULL,0);
    wbSendTranslated(e,translation,wasMarked,self.hasMarkedText,commits,^(ghostty_input_key_s key){
        [self sendTerminalKey:key];
    });
    if(_hostActions.count)wbWakeTerminalFind(self);
}
- (void)keyUp:(NSEvent *)e {
    if(e.keyCode==_pendingCommandCode)_pendingCommandTime=0;
    [_commandPresses removeIndex:e.keyCode];
    if(_surface)[self sendTerminalKey:wbTerminalKeyEvent(e,e,GHOSTTY_ACTION_RELEASE)];
}
- (void)flagsChanged:(NSEvent *)event {
    ghostty_input_action_e action;
    if(!_surface || self.hasMarkedText || !wbModifierAction(event.keyCode,event.modifierFlags,&action))return;
#ifdef WB_FIXTURES
    if(testing)self.modifierCount++;
#endif
    [self sendTerminalKey:wbTerminalKeyEvent(event,event,action)];
}
- (void)copy:(id)sender {
    ghostty_text_s sel={0};
    if(_surface && ghostty_surface_read_selection(_surface,&sel)) {
        ghostty_clipboard_content_s item={"text/plain",sel.text,sel.text_len};
        writeClip(NULL,GHOSTTY_CLIPBOARD_STANDARD,&item,1,false);
        ghostty_surface_free_text(_surface,&sel);
    }
}
- (void)paste:(id)sender {
    if(testing||self.locked)return;
    NSString *s=wbPasteText(filePasteboard(),NO);
    if(_surface && s.length) ghostty_surface_paste_text(_surface,s.UTF8String,[s lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
- (void)selectAll:(id)sender {
    if(_surface) ghostty_surface_binding_action(_surface,"select_all",10);
}
- (BOOL)terminalEquivalent:(NSEvent *)e {
    if(!_surface || e.type!=NSEventTypeKeyDown)return NO;
    ghostty_input_key_s key=wbTerminalKeyEvent(e,e,e.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS);
    // A performable binding (Shift+arrow without a selection) can fall
    // through to the PTY. Filter AppKit function-key scalars just as in
    // keyDown: so Ghostty retains Shift and encodes the physical key.
    NSString *text=wbEventText(e);
    key.text=text.UTF8String;
    if(!ghostty_surface_key_is_binding(_surface,key,NULL))return NO;
    // AppKit may consume a Control sequence leader (e.g. Control-X)
    // to finish a composition. Do not start a Ghostty sequence before
    // interpretKeyEvents: has delivered the input method's decision.
    if(self.hasMarkedText && (key.mods & GHOSTTY_MODS_CTRL) && !(key.mods & GHOSTTY_MODS_SUPER)){
        [self keyDown:e];
        return YES;
    }
    if(![self sendTerminalKey:key])return NO;
    [self recordCommandPress:e];
    if(_hostActions.count)wbWakeTerminalFind(self);
    return YES;
}
- (BOOL)matchesPendingCommand:(NSEvent *)e {
    return _pendingCommandTime!=0 && e.type==NSEventTypeKeyDown &&
        e.timestamp==_pendingCommandTime && e.keyCode==_pendingCommandCode &&
        e.modifierFlags==_pendingCommandFlags && (!e.window || e.window==self.window);
}
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    if(self.window.firstResponder!=self || e.type!=NSEventTypeKeyDown || !_surface)return NO;
    BOOL returning=[self matchesPendingCommand:e];
    // AppKit may check a synthetic Escape while resolving Command-Period.
    // That event has no timestamp and must not displace the real command.
    if(e.timestamp)_pendingCommandTime=0;
    ghostty_input_mods_e flags=mods(e);
    // Option and function keys may also have explicit surface bindings.
    // Keep text composition and its candidate navigation with AppKit.
    if(!(flags & (GHOSTTY_MODS_SUPER|GHOSTTY_MODS_CTRL)) &&
       (self.hasMarkedText || _leadSurrogate ||
        !(e.modifierFlags & (NSEventModifierFlagOption|NSEventModifierFlagFunction))))return NO;
    if([self terminalEquivalent:e])return YES;
    // AppKit reserves these control combinations before keyDown:.
    NSString *equivalent=nil;
    if([e.charactersIgnoringModifiers isEqual:@"\r"]){
        if(!(flags&GHOSTTY_MODS_CTRL))return NO;
        equivalent=@"\r";
    }else if([e.charactersIgnoringModifiers isEqual:@"/"]){
        if(!(flags&GHOSTTY_MODS_CTRL) ||
           (flags & (GHOSTTY_MODS_SHIFT|GHOSTTY_MODS_SUPER|GHOSTTY_MODS_ALT)))return NO;
        equivalent=@"_";
    }else{
        // Give system shortcuts the first pass. A synthetic Escape generated
        // by cancel: has timestamp zero and must never become terminal input.
        if(!e.timestamp || !(flags&(GHOSTTY_MODS_SUPER|GHOSTTY_MODS_CTRL)) ||
           self.hasMarkedText || _leadSurrogate)return NO;
        if(!returning){
            _pendingCommandTime=e.timestamp;
            _pendingCommandCode=e.keyCode;
            _pendingCommandFlags=e.modifierFlags;
            return NO;
        }
        equivalent=e.characters ?: @"";
    }
    NSEvent *event=[NSEvent keyEventWithType:e.type location:e.locationInWindow modifierFlags:e.modifierFlags
        timestamp:e.timestamp windowNumber:e.windowNumber context:nil characters:equivalent
        charactersIgnoringModifiers:equivalent isARepeat:e.isARepeat keyCode:e.keyCode];
    if(!event)return NO;
    [self keyDown:event];
    return YES;
}
- (void)insertText:(id)value replacementRange:(NSRange)range {
    if(!_surface || !([value isKindOfClass:NSString.class] || [value isKindOfClass:NSAttributedString.class]))return;
    NSString *s=plain(value);
    // AppKit can split one non-BMP scalar across two insertText calls.
    unichar lead=_leadSurrogate;
    [self unmarkText];
    // An explicit empty insertion cancels preedit. Record that the IME
    // handled the key so it cannot fall back to the physical key's text.
    if(!s.length){
        [_keyCommits addObject:@""];
        return;
    }
    if(s.length==1) {
        unichar unit=[s characterAtIndex:0];
        if(CFStringIsSurrogateHighCharacter(unit)){
            _leadSurrogate=unit;
            [_keyCommits addObject:@""];
            return;
        }
        if(CFStringIsSurrogateLowCharacter(unit)){
            if(!lead){[_keyCommits addObject:@""];return;}
            unichar pair[]={lead,unit};
            s=[NSString stringWithCharacters:pair length:2];
        }
    }
    if(!s.UTF8String)return;
    if(self.imeTest && !wbControlText(s))self.commits++;
    if(_keyCommits){
        [_keyCommits addObject:[s copy]];
        return;
    }
    [self sendTerminalKey:(ghostty_input_key_s){.action=GHOSTTY_ACTION_PRESS,.text=s.UTF8String}];
}
- (void)setMarkedText:(id)value selectedRange:(NSRange)selection replacementRange:(NSRange)range {
    if(self.imeTest) self.marks++;
    _leadSurrogate=0;
    self.marked=plain(value);
    selection.location=MIN(selection.location,_marked.length);
    selection.length=MIN(selection.length,_marked.length-selection.location);
    _selection=selection;
    if(_surface && !_keyCommits)ghostty_surface_preedit(_surface,_marked.UTF8String,[_marked lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
- (void)unmarkText {
    _leadSurrogate=0;
    if (_marked && _surface) ghostty_surface_preedit(_surface,NULL,0);
    _marked=nil;
}
- (BOOL)hasMarkedText { return _marked.length>0; }
- (NSRange)markedRange { return NSMakeRange(self.hasMarkedText?0:NSNotFound,_marked.length); }
- (NSRange)selectedRange {
    if(self.hasMarkedText)return _selection;
    ghostty_text_s text={0};
    if(!_surface || !ghostty_surface_read_selection(_surface,&text))return NSMakeRange(0,0);
    NSRange range=NSMakeRange(text.offset_start,text.offset_len);
    ghostty_surface_free_text(_surface,&text);
    return range;
}
- (NSArray *)validAttributesForMarkedText { return @[]; }
- (NSUInteger)characterIndexForPoint:(NSPoint)p { return NSNotFound; }
- (NSAttributedString *)attributedSubstringForProposedRange:(NSRange)r actualRange:(NSRangePointer)actual {
    if(!_surface || !r.length)return nil;
    ghostty_text_s text={0};
    if(!ghostty_surface_read_selection(_surface,&text))return nil;
    NSString *selected=[[NSString alloc] initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding];
    if(actual)*actual=NSMakeRange(text.offset_start,text.offset_len);
    ghostty_surface_free_text(_surface,&text);
    if(!selected.length)return nil;
    id font=CFBridgingRelease(ghostty_surface_quicklook_font(_surface));
    return [[NSAttributedString alloc] initWithString:selected attributes:font?@{NSFontAttributeName:font}:nil];
}
- (BOOL)replayCommandEvent:(NSEvent *)event {
    // Only replay inside the originating terminal. keyDown: clears the
    // pending timestamp before interpretKeyEvents: can invoke us recursively.
    if(![self matchesPendingCommand:event] || self.window.attachedSheet ||
       NSApp.modalWindow || self.window.firstResponder!=self)return NO;
    return [self performKeyEquivalent:event];
}
- (void)doCommandBySelector:(SEL)selector {
    [self replayCommandEvent:NSApp.currentEvent];
}
- (NSRect)firstRectForCharacterRange:(NSRange)r actualRange:(NSRangePointer)actual {
    double x=0,y=0,w=0,h=0;
    if(!_surface || !self.window)return NSZeroRect;
    ghostty_surface_size_s size=ghostty_surface_size(_surface);
    CGFloat scale=MAX(1,self.window.backingScaleFactor);
    ghostty_text_s selection={0};
    if(r.length && !self.hasMarkedText && !NSEqualRanges(r,self.selectedRange)
        && ghostty_surface_read_selection(_surface,&selection)){
        x=selection.tl_px_x-2;
        y=selection.tl_px_y+2;
        w=size.cell_width_px/scale;
        ghostty_surface_free_text(_surface,&selection);
    }else{
        ghostty_surface_ime_point(_surface,&x,&y,&w,&h);
    }
    if(!r.length && w>0){
        w=0;
        if(r.location!=NSNotFound && r.location<=_marked.length)x+=size.cell_width_px/scale*r.location;
    }
    if(actual) *actual=r;
    NSRect rect=NSMakeRect(x,self.bounds.size.height-y,w,MAX(size.cell_height_px/scale,h));
    NSRect screen=[self.window convertRectToScreen:[self convertRect:rect toView:nil]];
    if(self.imeTest && self.hasMarkedText){
        self.rects++;
        if(!NSIntersectsRect(NSInsetRect(screen,-0.5,0),[self.window convertRectToScreen:[self convertRect:self.bounds toView:nil]])){
            self.invalidRects++;
#ifdef WB_FIXTURES
            fprintf(stderr,"IME outside range=%lu,%lu x=%.2f y=%.2f w=%.2f h=%.2f bounds=%.2fx%.2f cells=%ux%u scale=%.1f\n",
                (unsigned long)r.location,(unsigned long)r.length,rect.origin.x,rect.origin.y,
                NSWidth(rect),NSHeight(rect),NSWidth(self.bounds),NSHeight(self.bounds),
                (unsigned)size.cell_width_px,(unsigned)size.cell_height_px,scale);
#endif
        }
    }
    return screen;
}
