// Find controls for the terminal, source and preview. The caller selects the target and owns its search session.
static NSPasteboard *wbTerminalFindBoard(void){
#ifdef WB_FIXTURES
    // Interactive PTY probes drive an ordinary window, outside smoke mode.
    // Their search terms must stay off the user's shared Find pasteboard.
    if(testing || getenv("WB_PRIVATE_TERMINAL_FIND")){
        static NSPasteboard *privateFind;
        if(!privateFind)privateFind=[NSPasteboard pasteboardWithUniqueName];
        return privateFind;
    }
#endif
    return [NSPasteboard pasteboardWithName:NSPasteboardNameFind];
}
extern uint32_t wb_terminal_find_delay(const uint8_t *,size_t);

@implementation WBSearch
- (void)syncPreviewWidth {
    if(![self.destination isKindOfClass:WKWebView.class])return;
    // The single-line editor can grow for a long query. For short or empty
    // queries it still needs to cover the visible field after reattachment.
    CGFloat width=self.contentSize.width;
    if(self.input.minSize.width!=width)
        self.input.minSize=NSMakeSize(width,self.input.minSize.height);
}
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self syncPreviewWidth];
}
- (void)applyUnmarkedStyle {
    [super applyUnmarkedStyle];
    BOOL terminal=[self.destination isKindOfClass:WBTerminal.class];
    self.drawsBackground=YES;
    if(terminal && self.terminalFill)self.backgroundColor=self.terminalFill;
    self.input.drawsBackground=!terminal;
    BOOL preview=[self.destination isKindOfClass:WKWebView.class];
    self.input.textContainer.lineFragmentPadding=terminal?0:(preview?4:5);
    self.input.minSize=NSMakeSize(0,terminal?16:20);
    if(preview) {
        NSColor *base=wbBackground ?: wbRGB(0x181b21);
        BOOL night=[[base colorUsingColorSpace:NSColorSpace.sRGBColorSpace] brightnessComponent]<0.5;
        self.backgroundColor=self.input.backgroundColor=night?wbRGB(0x2a2c33):NSColor.whiteColor;
    }
    [self syncPreviewWidth];
    self.input.textContainerInset=NSMakeSize(0,terminal?0:(preview?2:3));
    if(preview)self.input.insertionPointColor=NSColor.controlAccentColor;
    NSMutableDictionary *selection=[self.input.selectedTextAttributes mutableCopy];
    selection[NSForegroundColorAttributeName]=self.input.textColor;
    self.input.selectedTextAttributes=selection;
}
- (void)setPlaceholderAttributedString:(NSAttributedString *)value {
    [super setPlaceholderAttributedString:value];
    if([self.destination isKindOfClass:WKWebView.class] && self.input.hint){
        NSMutableAttributedString *hint=[self.input.hint mutableCopy];
        [hint addAttribute:NSForegroundColorAttributeName value:NSColor.placeholderTextColor
                     range:NSMakeRange(0,hint.length)];
        self.input.hint=hint;
    }
}
- (void)publishNeedle {
    if(self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    NSPasteboard *board=wbTerminalFindBoard();
    NSString *text=self.stringValue;
    if([text isEqual:[board stringForType:NSPasteboardTypeString]])return;
    [board clearContents];
    [board setString:text forType:NSPasteboardTypeString];
}
- (void)readNeedle:(NSNotification *)note {
    if(self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    // Only a mounted overlay follows application activation. A retained
    // split keeps its own query until undo. Initial seeding passes nil.
    if(note && (((WBTerminal *)self.destination).parked || !self.window || self.hiddenOrHasHiddenAncestor))return;
    NSString *text=[wbTerminalFindBoard() stringForType:NSPasteboardTypeString];
    if(text && ![text isEqual:self.stringValue]){
        self.stringValue=text;
        [self.input setSelectedRange:NSMakeRange(0,text.length)];
        [self scheduleSearch];
    }
}
- (void)seedNeedle:(NSString *)text {
    if(!text.length || self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    self.stringValue=text;
    [self publishNeedle];
    [self scheduleSearch];
}
- (void)textDidChange:(NSNotification *)note {
    [self publishNeedle];
    [self scheduleSearch];
}
- (void)scheduleSearch {
    NSUInteger token=++_generation;
    if(self.input.hasMarkedText)return;
    _backwards=NO;
    _matched=_missed=NO;
    BOOL terminal=[self.destination isKindOfClass:WBTerminal.class];
    uint32_t delay=160;
    if(terminal){
        NSString *text=self.stringValue;
        if([text isEqual:self.lastTerminal])return;
        delay=wb_terminal_find_delay((const uint8_t *)text.UTF8String,[text lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
        if(!delay){[self applyQuery];return;}
    }
    __weak WBSearch *weak=self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,delay*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        WBSearch *field=weak;
        if(token==field.generation && field.destination && !field.input.hasMarkedText)[field applyQuery];
    });
}
- (BOOL)textView:(NSTextView *)textView doCommandBySelector:(SEL)cmd {
    if(textView.hasMarkedText)return NO;
    if(cmd==@selector(insertNewline:)){
        [self searchBackwards:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift)!=0];return YES;
    }
    return NO;
}
- (void)applyQuery {
    if(self.input.hasMarkedText)return;
    if(![self.destination isKindOfClass:WBTerminal.class]){
        [self searchBackwards:NO];
        return;
    }
    WBTerminal *v=(WBTerminal *)self.destination;
    NSString *needle=self.stringValue;
    if(!v.surface || [needle isEqual:self.lastTerminal])return;
    // Ghostty owns the count and current index. It resets both on a new
    // search, but deliberately sends no updates for an ASCII case-only edit.
    // Clearing the field stops the thread and keeps the overlay open.
    if(!needle.length)v.searchTotal=v.searchSelected=-1;
    self.lastTerminal=needle;
    NSString *cmd=[@"search:" stringByAppendingString:needle];
    ghostty_surface_binding_action(v.surface,cmd.UTF8String,[cmd lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    v.searchEnded=NO;
}
- (void)searchBackwards:(BOOL)backwards {
    if(self.input.hasMarkedText)return;
    NSView *dest=self.destination;
    if([dest isKindOfClass:WBTerminal.class]){
        // Navigate the current matches without cancelling a pending edit.
        WBTerminal *v=(WBTerminal *)dest;
        const char *cmd=backwards?"navigate_search:previous":"navigate_search:next";
        if(v.surface)ghostty_surface_binding_action(v.surface,cmd,strlen(cmd));
        return;
    }
    NSUInteger generation=++_generation;
    _matched=NO;
    _missed=NO;
    NSString *needle=self.stringValue;
    if(!needle.length)return;
    if ([dest isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)dest navigationDelegate];
        self.backwards=backwards;
        // The active document's delegate will replay the latest request
        // after navigation. Never search the previous or failed document.
        if(handler.navigation || (handler.file && !handler.loaded)) return;
#ifdef WB_FIXTURES
        if(testing) { handler.findCount++; handler.lastBackwards=backwards; }
#endif
        WKFindConfiguration *config=[WKFindConfiguration new];
        config.backwards=backwards;
        config.wraps=YES;
        __weak WBSearch *field=self;
        [(WKWebView *)dest findString:needle withConfiguration:config completionHandler:^(WKFindResult *result){
            WBSearch *current=field;
            if(!current || generation!=current.generation || current.input.hasMarkedText) return;
            current.matched=result.matchFound;
            current.missed=!result.matchFound;
        }];
    } else if ([dest isKindOfClass:NSScrollView.class]) {
        NSTextView *v=(NSTextView *)[(NSScrollView *)dest documentView];
        NSUInteger start=MIN(NSMaxRange(v.selectedRange),v.string.length);
        NSStringCompareOptions options=NSCaseInsensitiveSearch | (backwards ? NSBackwardsSearch : 0);
        NSRange range=backwards ? NSMakeRange(0,MIN(v.selectedRange.location,v.string.length)) : NSMakeRange(start,v.string.length-start);
        NSRange match=[v.string rangeOfString:needle options:options range:range];
        if(match.location==NSNotFound) match=[v.string rangeOfString:needle options:options];
        if(match.location!=NSNotFound) {
            self.matched=YES;
            v.selectedRange=match;
            [v scrollRangeToVisible:match];
            [v showFindIndicatorForRange:match];
        } else self.missed=YES;
    }
}
@end
void wb_search_step(void *bar,bool backwards) {
    [(__bridge WBSearch *)bar searchBackwards:backwards];
}
void wb_search_count(void *ptr, intptr_t *counts){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(!field.stringValue.length||![field.destination isKindOfClass:WBTerminal.class])return;
    WBTerminal *t=(WBTerminal *)field.destination;
    counts[0]=t.searchSelected;
    counts[1]=t.searchTotal;
}
#ifdef WB_FIXTURES
bool wb_fixture_editor_draft(void *ptr){
    WBSourceView *editor=wb_source(ptr);
    if(!testing || !editor.editable || editor.hasMarkedText)return false;
    const uint64_t before=editor.revision;
    [editor insertText:@"崩溃前未保存的变更😀\ne\u0301\n" replacementRange:NSMakeRange(0,editor.string.length)];
    [editor setSelectedRange:NSMakeRange(4,2)];
    return editor.revision!=before;
}
bool wb_fixture_source_mark(void *ptr,bool begin){
    WBSourceView *editor=wb_source(ptr);
    // The recovery test directly delivers an NSTextInputClient transaction.
    // The window-find test still requires the real key window and responder.
    bool direct=getenv("WB_DRAFT_RESTORE")!=NULL;
    if(!testing || !editor.editable || (!direct && !editor.window.keyWindow))return false;
    if(begin){
        if(editor.hasMarkedText || (!direct && ![editor.window makeFirstResponder:editor]))return false;
        [editor setSelectedRange:NSMakeRange(editor.string.length,0)];
        [editor setMarkedText:@"pin" selectedRange:NSMakeRange(3,0)
             replacementRange:NSMakeRange(NSNotFound,0)];
        return editor.hasMarkedText;
    }
    if((!direct && editor.window.firstResponder!=editor) || !editor.hasMarkedText)return false;
    [editor insertText:@"" replacementRange:editor.markedRange];
    return !editor.hasMarkedText;
}
#endif
bool wb_find_source(void *ptr,int command){
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    WBSourceView *text=scroll.documentView;
    if(!scroll.window)return false;
    // Reading visibility must not dismiss a live bar during IME composition.
    if(command==4)return scroll.findBarVisible;
    if(command==5)return scroll.window.firstResponder==text && !text.hiddenOrHasHiddenAncestor;
    if(text.hasMarkedText)return false;
    NSMenuItem *item=[NSMenuItem new];
    switch(command){
        case 0:item.tag=NSTextFinderActionShowFindInterface;break;
        case 1:item.tag=NSTextFinderActionNextMatch;break;
        case 2:item.tag=NSTextFinderActionPreviousMatch;break;
        case 3:item.tag=NSTextFinderActionHideFindInterface;break;
        default:return false;
    }
    [text performTextFinderAction:item];
#ifdef WB_FIXTURES
    if(testing && command==1 && getenv("WB_CATALOG_TEST"))
        fprintf(stderr,"Window find native_next=true\n");
    if(testing && getenv("WB_GIT_DRAFT_TEST") && scroll.window.sheetParent && text.showsCaretBand)
        fprintf(stderr,"Merge find native=%d\n",command);
#endif
    return true;
}
bool wb_terminal_locked(void *ptr){return [(__bridge WBTerminal *)ptr locked];}
bool wb_terminal_command(void *ptr,const char *command){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return false;
    if(!strcmp(command,"paste_from_selection")){
        if(v.locked||v.hasMarkedText||v.window.firstResponder!=v||
           !wbPasteText(wbSelectionBoard(),NO).length)return false;
    }
    return ghostty_surface_binding_action(v.surface,command,strlen(command));
}
bool wb_has_terminal_selection(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.surface && ghostty_surface_has_selection(v.surface);
}
bool wb_find_selected(void *bar){
    WBSearch *field=(__bridge WBSearch *)bar;
    if(![field.destination isKindOfClass:WBTerminal.class])return false;
    WBTerminal *v=(WBTerminal *)field.destination;
    ghostty_text_s sel={0};
    if(!v.surface||!ghostty_surface_read_selection(v.surface,&sel))return false;
    NSString *text=[[NSString alloc] initWithBytes:sel.text length:sel.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&sel);
    if(!text.length)return false;
    [field seedNeedle:text];
    return true;
}
bool wb_terminal_find_nonempty(void *ptr){
    WBSearch *field=(__bridge WBSearch *)ptr;
    return [field.destination isKindOfClass:WBTerminal.class] && field.stringValue.length!=0;
}
// The embedded NSScrollView occupies a hole in GPUI's overlay. Paint the
// field backing here so its transparent text view cannot expose the PTY.
void wb_terminal_find_background(void *ptr,uint32_t rgb){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(![field.destination isKindOfClass:WBTerminal.class])return;
    if(field.terminalFill && wbPackedColor(field.terminalFill)==rgb)return;
    field.terminalFill=wbRGB(rgb);
    field.backgroundColor=field.terminalFill;
}
void wb_terminal_find_seed(void *ptr,const char *needle){
    [(__bridge WBSearch *)ptr seedNeedle:[NSString stringWithUTF8String:needle]];
}
// The native view covers the inside edge of the GPUI focus ring.
void wb_preview_find_ring(void *ptr,uint32_t rgba){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(field.previewRing==rgba)return;
    field.previewRing=rgba;
    field.wantsLayer=YES;
    field.layer.borderColor=[wbRGB(rgba>>8) colorWithAlphaComponent:(rgba&255)/255.].CGColor;
    field.layer.borderWidth=rgba?1.5:0;
}
void wb_select_find_text(void *ptr){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if((![field.destination isKindOfClass:WBTerminal.class] &&
        ![field.destination isKindOfClass:WKWebView.class]) || field.input.hasMarkedText ||
       field.window.firstResponder==field.input || !field.stringValue.length)return;
    [field.input setSelectedRange:NSMakeRange(0,field.stringValue.length)];
    [field.input scrollRangeToVisible:NSMakeRange(0,0)];
}
bool wb_search_ended(void *bar){
    NSView *dest=[(__bridge WBSearch *)bar destination];
    return [dest isKindOfClass:WBTerminal.class] && ((WBTerminal *)dest).searchEnded;
}
bool wb_search_missed(void *bar) { return [(__bridge WBSearch *)bar missed]; }
void *wb_search(void) {
    WBSearch *s=[[WBSearch alloc] initWithFrame:NSMakeRect(0,0,300,24)];
    [NSNotificationCenter.defaultCenter addObserver:s selector:@selector(readNeedle:) name:NSApplicationDidBecomeActiveNotification object:NSApp];
    return (__bridge_retained void *)s;
}
void wb_preview_query(void *bar,void *output,void (*receive)(void *,const uint8_t *,size_t)) {
    WBSearch *field=(__bridge WBSearch *)bar;
    if(![field.destination isKindOfClass:WKWebView.class] || field.input.hasMarkedText) return;
    NSData *data=[field.stringValue dataUsingEncoding:NSUTF8StringEncoding];
    receive(output,data.bytes,data.length);
}
void wb_target(void *bar,void *target,const char *label,const char *query) {
    WBSearch *field=(__bridge WBSearch *)bar;
    wb_preview_find_ring(bar,0);
    WBTerminal *old=(WBTerminal *)field.destination;
    if([old isKindOfClass:WBTerminal.class] && old.surface){
        old.findResizeRows=0;
        old.searchTotal=old.searchSelected=-1;
        ghostty_surface_binding_action(old.surface,"end_search",10);
    }
    if([old isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)old navigationDelegate];
        if(handler.searchField==field) handler.searchField=nil;
    }
    field.generation++;
    field.backwards=NO;
    field.matched=NO;
    field.missed=NO;
    field.lastTerminal=nil;
    field.destination=(__bridge NSView *)target;
    [field applyFont];
    if([field.destination isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)field.destination navigationDelegate];
        handler.searchField=field;
    }
    if([field.destination isKindOfClass:WBTerminal.class]){
        WBTerminal *t=(WBTerminal *)field.destination;
        t.searchEnded=NO;
        t.searchTotal=t.searchSelected=-1;
    }
    field.placeholderAttributedString=[[NSAttributedString alloc] initWithString:[NSString stringWithUTF8String:label]];
    field.input.accessibilityLabel=field.placeholderAttributedString.string;
    field.stringValue=[field.destination isKindOfClass:WKWebView.class] ? [NSString stringWithUTF8String:query] : @"";
    if([field.destination isKindOfClass:WBTerminal.class]){
        if(*query)[field seedNeedle:[NSString stringWithUTF8String:query]];
        else [field readNeedle:nil];
    }else if(field.stringValue.length) [field scheduleSearch];
}
bool wb_search_focused(void *bar) {
    WBInput *field=(__bridge WBInput *)bar;
    return testing && field.window && field.window.firstResponder==field.input;
}
#ifdef WB_FIXTURES
bool wb_fixture_needle(void *ptr,const char *text){
    if(!testing)return false;
    WBSearch *field=(__bridge WBSearch *)ptr;
    NSString *needle=[NSString stringWithUTF8String:text];
    return [field.destination isKindOfClass:WBTerminal.class] &&
        [field.stringValue isEqual:needle] && [field.lastTerminal isEqual:needle];
}
bool wb_fixture_terminal_find(void *ptr,uint32_t stage){
    if(!testing)return false;
    WBSearch *field=(__bridge WBSearch *)ptr;
    NSPasteboard *board=wbTerminalFindBoard();
    NSString *seed=@"终端😀";
    if(stage==0){
        if([board.name isEqual:NSPasteboardNameFind] || [board.name isEqual:NSPasteboardNameGeneral])return false;
        [board clearContents];
        return [board setString:seed forType:NSPasteboardTypeString];
    }
    // Exercise the activation callback with a private find pasteboard only.
    if(stage==7){
        if(![field.destination isKindOfClass:WBTerminal.class] ||
           !((WBTerminal *)field.destination).parked || (field.window && !field.hiddenOrHasHiddenAncestor) ||
           [board.name isEqual:NSPasteboardNameFind] || [board.name isEqual:NSPasteboardNameGeneral])return false;
        NSString *old=[field.stringValue copy];
        [board clearContents];
        if(![board setString:seed forType:NSPasteboardTypeString] || [old isEqual:seed])return false;
        [field readNeedle:[NSNotification notificationWithName:NSApplicationDidBecomeActiveNotification object:NSApp]];
        return [old isEqual:field.stringValue] && [old isEqual:field.lastTerminal];
    }
    if(![field.destination isKindOfClass:WBTerminal.class] || !field.window || field.hiddenOrHasHiddenAncestor)return false;
    NSString *text=field.stringValue;
    NSString *current=[board stringForType:NSPasteboardTypeString];
    BOOL all=NSEqualRanges(field.input.selectedRange,NSMakeRange(0,text.length));
    switch(stage){
        case 1:return all && [seed isEqual:text] && [current isEqual:seed] &&
            [field.lastTerminal isEqual:seed] && !field.input.drawsBackground &&
            field.drawsBackground && field.contentView.drawsBackground &&
            field.terminalFill.alphaComponent==1 && [field.backgroundColor isEqual:field.terminalFill];
        case 2:{
            NSNotification *changed=[NSNotification notificationWithName:NSTextDidChangeNotification object:field.input];
            [field.input setMarkedText:@"pinyin" selectedRange:NSMakeRange(6,0) replacementRange:NSMakeRange(0,text.length)];
            [field textDidChange:changed];
            BOOL ignored=field.input.hasMarkedText && [[board stringForType:NSPasteboardTypeString] isEqual:seed];
            [field.input unmarkText];
            // Committing a marked string can deliver textDidChange synchronously.
            NSString *committed=field.lastTerminal;
            field.stringValue=@"中e\u0301";
            [field textDidChange:changed];
            BOOL deferred=[field.lastTerminal isEqual:committed] && ![field.lastTerminal isEqual:field.stringValue] && [[board stringForType:NSPasteboardTypeString] isEqual:field.stringValue];
            field.stringValue=@"长词📝";
            [field textDidChange:changed];
            BOOL immediate=[field.lastTerminal isEqual:field.stringValue];
            field.stringValue=@"终端";
            [field textDidChange:changed];
            BOOL replaced=[field.lastTerminal isEqual:@"长词📝"];
            fprintf(stderr,"Find pending marked=%d deferred=%d immediate=%d replaced=%d\n",ignored,deferred,immediate,replaced);
            return ignored && deferred && immediate && replaced;
        }
        case 3:return [field.lastTerminal isEqual:@"终端"] && [current isEqual:@"终端"] && [text isEqual:current];
        case 4:{
            [board clearContents];
            [board setString:seed forType:NSPasteboardTypeString];
            [field readNeedle:[NSNotification notificationWithName:NSApplicationDidBecomeActiveNotification object:NSApp]];
            return [field.stringValue isEqual:seed] && NSEqualRanges(field.input.selectedRange,NSMakeRange(0,seed.length));
        }
        case 5:
            field.stringValue=@"";
            [field textDidChange:[NSNotification notificationWithName:NSTextDidChangeNotification object:field.input]];
            return !field.stringValue.length && !field.lastTerminal.length && ![board stringForType:NSPasteboardTypeString].length;
        case 6:return [text containsString:seed] && [text isEqual:current] && [field.lastTerminal isEqual:current];
        case 8:
            if(!all || ![text isEqual:seed])return false;
            [field.input setSelectedRange:NSMakeRange(text.length,0)];
            return !field.input.selectedRange.length;
    }
    return false;
}
#endif
bool wb_check_find(void *bar,bool start) {
    WBSearch *field=(__bridge WBSearch *)bar;
    if(!testing || !field.destination) return false;
    if(start) {
        field.stringValue=@"终端";
        [field applyQuery];
    }
    return field.matched;
}
