// NSTextView owns IME composition. Only completed commands leave the field.
typedef struct {uint16_t key; double pressed, released;} WBShift;
extern int wb_shift_event(WBShift *,uint16_t,bool,double);
@interface WBQuery : WBInput {
    WBShift _shift;
}
@property NSInteger lineLimit, minimumLines;
@property BOOL choosingFolder;
@property(copy) NSString *folderChoice;
#ifdef WB_FIXTURES
@property(copy) NSString *fixtureFolderTarget;
#endif
@property BOOL fileFindEnabled, fileFindPending;
@property(weak) WBQuery *tabPeer;
@property BOOL branchFilter, plainField, appearanceField;
@property(weak) WBTerminal *anchor, *seedTerminal, *pendingTerminal;
@property(weak) NSView *projectHost;
@property(strong) id monitor;
@property(copy) NSString *seed,*pending;
- (void)observe:(NSEvent *)event;
@property(strong) NSMutableArray<NSNumber *> *commands;
@end
static NSString *wb_search_seed(NSString *text, NSRange range) {
    if (range.location > text.length || range.length > text.length - range.location) return @"";
    range.length = MIN(range.length, 4096);
    // Match String(decoding: selection.utf16.prefix(4096), as: UTF16.self).
    // A selection may also start inside a pair. Never pass ill-formed UTF-16
    // to UTF8String, which could silently discard the entire selection.
    if (!range.length) return @"";
    BOOL low = CFStringIsSurrogateLowCharacter([text characterAtIndex:range.location]);
    BOOL high = CFStringIsSurrogateHighCharacter([text characterAtIndex:NSMaxRange(range)-1]);
    if (!low && !high) return [text substringWithRange:range];
    if (low) { range.location++; range.length--; }
    if (high) range.length--;
    return [NSString stringWithFormat:@"%@%@%@", low?@"\uFFFD":@"", [text substringWithRange:range], high?@"\uFFFD":@""];
}

static NSString *wbTerminalSeed(WBTerminal *term){
    ghostty_text_s selection={0};
    if(!term.surface || term.passwordInput || !ghostty_surface_read_selection(term.surface,&selection))return nil;
    NSString *value=[[NSString alloc] initWithBytes:selection.text length:selection.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(term.surface,&selection);
    return value.length?wb_search_seed(value,NSMakeRange(0,value.length)):nil;
}
extern bool wb_observed_process(void *,const char *,uint64_t *);
static NSString *wbCodexSelection(WBTerminal *term,const uint8_t *path,size_t length){
    if(!term.tuiSelection || !term.surface || term.passwordInput || term.hasMarkedText ||
       term.hiddenOrHasHiddenAncestor || term.parked || term.paneHidden ||
       !length || length>=PATH_MAX)return nil;
    char cli[PATH_MAX];
    memcpy(cli,path,length);
    cli[length]=0;
    uint64_t before[3],after[3];
    void *ptr=(__bridge void *)term;
    if(!wb_observed_process(ptr,cli,before))return nil;
    NSPoint a=term.tuiPress,b=term.tuiRelease;
    CGFloat height=NSHeight(term.bounds);
    ghostty_text_s text={0};
    if(!ghostty_surface_read_inverse_run(term.surface,a.x,height-a.y,b.x,height-b.y,&text))return nil;
    NSString *value=[[NSString alloc] initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(term.surface,&text);
    if(!wb_observed_process(ptr,cli,after) || memcmp(before,after,sizeof(before)))return nil;
    return wb_search_seed(value,NSMakeRange(0,value.length));
}
@implementation WBQuery
- (void)applyUnmarkedStyle {
    [super applyUnmarkedStyle];
    if(!self.appearanceField)return;
    self.input.textContainerInset=NSMakeSize(0,2);
    self.input.textContainer.lineFragmentPadding=self.hexColor?3:8;
    self.input.insertionPointColor=NSColor.controlAccentColor;
    self.backgroundColor=self.input.backgroundColor=[NSColor colorWithName:nil dynamicProvider:^NSColor *(NSAppearance *appearance){
        NSString *match=[appearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua,NSAppearanceNameAqua]];
        return [match isEqual:NSAppearanceNameDarkAqua]?wbRGB(0x2d2c2a):NSColor.whiteColor;
    }];
}
- (void)setPlaceholderAttributedString:(NSAttributedString *)value {
    [super setPlaceholderAttributedString:value];
    if(!self.appearanceField || !value.length)return;
    self.input.hint=[[NSAttributedString alloc] initWithString:value.string attributes:@{
        NSForegroundColorAttributeName:NSColor.placeholderTextColor, NSFontAttributeName:self.fieldFace}];
}
- (void)dealloc { if(_monitor) [NSEvent removeMonitor:_monitor]; }
- (void)shiftKey:(uint16_t)code down:(BOOL)down at:(double)time responder:(NSResponder *)responder {
    int action=wb_shift_event(&_shift,code,down,time);
    if(action==2)return;
    WBTerminal *term=[responder isKindOfClass:WBTerminal.class]?(WBTerminal *)responder:nil;
    if(action==1){
        self.seedTerminal=term;
        self.seed=wbTerminalSeed(term);
        return;
    }
    if(action==3){
        wbWakeWindow(self.projectHost.window);
        self.pending=@"";
        self.pendingTerminal=term==self.seedTerminal?term:nil;
        if(term){
            NSString *saved=(term==self.seedTerminal)?self.seed:nil;
            self.pending=saved ?: wbTerminalSeed(term) ?: @"";
        }else if([responder isKindOfClass:NSTextView.class]){
            NSTextView *editor=(NSTextView *)responder;
            NSRange r=editor.selectedRange;
            if(![(id)editor.delegate isKindOfClass:NSSecureTextField.class] && !editor.hasMarkedText &&
               r.length && r.location<editor.string.length && r.length<=editor.string.length-r.location)
                self.pending=wb_search_seed(editor.string,r);
        }
    }
    self.seedTerminal=nil;
    self.seed=nil;
}
- (void)observe:(NSEvent *)event {
    NSWindow *window=self.projectHost.window;
    NSUInteger flags=event.modifierFlags & (NSEventModifierFlagShift|NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagFunction);
    BOOL valid=window && window==NSApp.keyWindow && !window.attachedSheet && !NSApp.modalWindow &&
        event.type==NSEventTypeFlagsChanged && (!flags || flags==NSEventModifierFlagShift);
    NSResponder *responder=window.firstResponder;
    if(valid && _anchor && _anchor.window==window && !_anchor.hiddenOrHasHiddenAncestor &&
       (responder==window || ([responder isKindOfClass:NSView.class] && [_anchor isDescendantOf:(NSView *)responder])))
        responder=_anchor;
    [self shiftKey:valid?event.keyCode:0 down:flags!=0 at:event.timestamp responder:responder];
}

- (BOOL)textView:(NSTextView *)text doCommandBySelector:(SEL)cmd {
    if(text.hasMarkedText) return NO;
    // Plain fields do not drive a result list. Let TextKit move the caret
    // instead of queuing unused commands ahead of Escape or Return.
    if(self.plainField && (cmd==@selector(moveUp:) || cmd==@selector(moveDown:)))return NO;
    if(self.launcherCommand && (cmd==@selector(insertTab:) || cmd==@selector(insertBacktab:)) &&
       !(NSApp.currentEvent.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption))){
        // Both directions visit the other editor. Finish before AppKit
        // dispatches the next key, even if it is already in the queue.
        WBQuery *peer=self.tabPeer;
        NSWindow *window=text.window;
        if(window.firstResponder==text && peer.window==window && peer.launcherCommand &&
           peer.input.editable && !peer.input.hasMarkedText && !window.attachedSheet){
            [peer.input wbRequestInputFocus];
            if(window.firstResponder==peer.input)
                [peer.input setSelectedRange:NSMakeRange(0,peer.input.string.length)];
        }
        return YES;
    }
    if(self.branchFilter && cmd!=@selector(cancelOperation:)){
        NSEvent *event=NSApp.currentEvent;
        if(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagShift))return NO;
        if(cmd==@selector(insertTab:)){[_commands addObject:@4];return YES;}
        if(cmd==@selector(insertNewline:))return YES;
    }
    if(!self.usesSingleLineMode && cmd!=@selector(cancelOperation:)){
        if(cmd==@selector(insertNewline:)){
            [text insertNewlineIgnoringFieldEditor:nil];
            return YES;
        }
        return NO;
    }
    if(cmd==@selector(moveUp:)) [_commands addObject:@(-1)];
    else if(cmd==@selector(moveDown:)) [_commands addObject:@1];
    else if(cmd==@selector(insertNewline:)) [_commands addObject:@2];
    else if(cmd==@selector(cancelOperation:)) [_commands addObject:@3];
    else return NO;
    return YES;
}
@end
void *wb_query(void){
    WBQuery *q=[[WBQuery alloc] initWithFrame:NSMakeRect(0,0,300,24)];
    q.commands=[NSMutableArray array];
    return (__bridge_retained void *)q;
}
static void wbStylePlainField(WBQuery *q){
    q.drawsBackground=YES;
    q.input.drawsBackground=YES;
    q.input.textContainer.lineFragmentPadding=0;
    q.input.accessibilityLabel=q.placeholderAttributedString.string;
}
void wb_plain_field(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.plainField=YES;
    wbStylePlainField(q);
}
void wb_tree_filter(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.treeFilter=YES;
    q.drawsBackground=YES;
    q.input.drawsBackground=YES;
    q.input.accessibilityLabel=q.placeholderAttributedString.string;
    [q applyFont];
}
void wb_branch_filter(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.branchFilter=YES;
    q.input.accessibilityLabel=q.placeholderAttributedString.string;
    q.drawsBackground=YES;
    q.input.drawsBackground=YES;
}
void wb_multiline(void *ptr,int lines){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.usesSingleLineMode=NO;
    q.input.textContainer.maximumNumberOfLines=0;
    q.lineLimit=lines;
}
void wb_basket_field(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    // The Codex request is a vertically growing text field, not an editor.
    q.input.wrappingTextField=YES;
    q.minimumLines=1;
    q.drawsBackground=q.contentView.drawsBackground=q.input.drawsBackground=NO;
    q.input.textContainer.lineFragmentPadding=0;
    q.input.textContainerInset=NSZeroSize;
    q.input.minSize=NSZeroSize;
    q.input.accessibilityLabel=q.placeholderAttributedString.string;
}
static void wbMessageStyle(void *ptr,int minimum,int lines){
    WBQuery *q=(__bridge WBQuery *)ptr;
    wb_multiline(ptr,lines);
    q.minimumLines=minimum;
    q.drawsBackground=YES;
    q.input.drawsBackground=YES;
    q.input.textContainer.lineFragmentPadding=0;
}
void wb_message_field(void *ptr,int minimum,int lines){
    // ProjectTextField(axis: .vertical) wraps but reports AXTextField.
    wbMessageStyle(ptr,minimum,lines);
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.input.wrappingTextField=YES;
}
// Keep the NSTextView selection across status refreshes and let the system
// handle composed characters, copy, context menus, wrapping and scrolling.
static CGFloat wbReadOnlyLabel(WBQuery *q,NSString *value,CGFloat width,uint32_t lines,BOOL middle,NSFont *face){
    NSTextView *view=q.input;
    if(view.editable){
        wbMessageStyle((__bridge void *)q,1,INT_MAX);
        view.editable=NO;
        view.selectable=YES;
        view.minSize=NSZeroSize;
        view.textContainerInset=NSZeroSize;
        view.textContainer.widthTracksTextView=NO;
    }
    if(![view.font isEqual:face])view.font=face;
    NSTextContainer *container=view.textContainer;
    NSLineBreakMode mode=lines?(middle?NSLineBreakByTruncatingMiddle:NSLineBreakByTruncatingTail):NSLineBreakByWordWrapping;
    if(container.maximumNumberOfLines!=lines)container.maximumNumberOfLines=lines;
    if(container.lineBreakMode!=mode)container.lineBreakMode=mode;
    if(view.textContainer.containerSize.width!=width)
        view.textContainer.containerSize=NSMakeSize(width,1000000);
    if(![view.string isEqualToString:value]){
        view.string=value;
        view.selectedRange=NSMakeRange(0,0);
        [view scrollRangeToVisible:view.selectedRange];
    }
    [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
    return ceil(NSHeight([view.layoutManager usedRectForTextContainer:view.textContainer]));
}
float wb_selectable_label(void *ptr,const char *text,float width,uint32_t lines,bool middle,bool caption){
    NSFont *face=wbInterfaceFont ?: [NSFont systemFontOfSize:13];
    if(caption)face=[NSFont fontWithDescriptor:face.fontDescriptor size:MAX(8,face.pointSize-2)] ?: face;
    return wbReadOnlyLabel((__bridge WBQuery *)ptr,[NSString stringWithUTF8String:text],width,lines,middle,face);
}
// Keep the native selection, contextual menu and system label colors over
// GPUI's under-window material, without an opaque editor background.
float wb_about_label(void *ptr,const char *text,float width,unsigned char role){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSFont *face=wbInterfaceFont;
    if(role==0){
        face=face?[NSFontManager.sharedFontManager convertFont:face toHaveTrait:NSBoldFontMask]:
            [NSFont boldSystemFontOfSize:22];
    }else{
        CGFloat size=face?MAX(8,face.pointSize-2):(role==1?11:12);
        if(role==3)face=[NSFont monospacedSystemFontOfSize:size weight:NSFontWeightRegular];
        else face=face?[NSFont fontWithDescriptor:face.fontDescriptor size:size]:[NSFont systemFontOfSize:size];
    }
    wbReadOnlyLabel(q,[NSString stringWithUTF8String:text],width,0,NO,face);
    q.drawsBackground=q.contentView.drawsBackground=q.input.drawsBackground=NO;
    q.hasVerticalScroller=NO;
    q.hasHorizontalScroller=NO;
    NSTextAlignment alignment=role==2?NSTextAlignmentRight:role==3?NSTextAlignmentLeft:NSTextAlignmentCenter;
    if(q.input.alignment!=alignment)q.input.alignment=alignment;
    NSColor *ink=role==0||role==2?NSColor.labelColor:[NSColor.labelColor colorWithAlphaComponent:.8];
    if(![q.input.textColor isEqual:ink])q.input.textColor=ink;
    [q.input.layoutManager ensureLayoutForTextContainer:q.input.textContainer];
    return ceil(NSHeight([q.input.layoutManager usedRectForTextContainer:q.input.textContainer]));
}
// Read-only scrolling list. Let the native view track sheet resizing,
// reflow long filenames, select text, and scroll through a large index.
void wb_clip_text(void *ptr,const char *text){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSTextView *v=q.input;
    if(v.editable){
        wbMessageStyle(ptr,1,INT_MAX);
        q.hasVerticalScroller=YES;
        q.autohidesScrollers=YES;
        v.editable=NO;
        v.selectable=YES;
        v.textContainerInset=NSMakeSize(5,5);
        v.textContainer.lineFragmentPadding=0;
    }
    q.backgroundColor=v.backgroundColor=NSColor.textBackgroundColor;
    v.textColor=NSColor.textColor;
    v.font=[NSFont monospacedSystemFontOfSize:NSFont.systemFontSize weight:NSFontWeightRegular];
    v.string=[NSString stringWithUTF8String:text];
    v.selectedRange=NSMakeRange(0,0);
    [v scrollRangeToVisible:v.selectedRange];
}
void wb_file_rows(void *ptr,const char *text) {
    WBQuery *q=(__bridge WBQuery *)ptr;
    wbMessageStyle(ptr,1,INT_MAX);
    q.hasVerticalScroller=YES;
    q.autohidesScrollers=YES;
    NSTextView *view=q.input;
    view.editable=NO;
    view.selectable=YES;
    view.textContainerInset=NSMakeSize(8,8);
    NSMutableParagraphStyle *style=[NSMutableParagraphStyle new];
    style.paragraphSpacing=5;
    style.lineBreakMode=NSLineBreakByWordWrapping;
    view.defaultParagraphStyle=style;
    view.string=[NSString stringWithUTF8String:text];
    [view.textStorage addAttribute:NSParagraphStyleAttributeName value:style range:NSMakeRange(0,view.string.length)];
    view.selectedRange=NSMakeRange(0,0);
    [view scrollRangeToVisible:view.selectedRange];
}
#ifdef WB_FIXTURES
bool wb_fixture_input_label(void *ptr,const char *expected,bool command){
    WBInput *q=(__bridge WBInput *)ptr;
    if(!testing || !q.window || q.hiddenOrHasHiddenAncestor || !q.input.editable)return false;
    NSString *label=[NSString stringWithUTF8String:expected];
    BOOL named=[q.input.accessibilityLabel isEqualToString:label];
    NSFont *face=wbInterfaceFont ?: [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    BOOL font=!command || [q.input.font isEqual:face];
    if(command){
        if(![q isKindOfClass:WBQuery.class])return false;
        WBQuery *peer=((WBQuery *)q).tabPeer;
        if(peer==q || peer.tabPeer!=q || !peer.launcherCommand || peer.window!=q.window)return false;
    }
    fprintf(stderr,"Field AX name=%s matched=%d font=%d command=%d\n",expected,named,font,command);
    return named && font;
}
bool wb_fixture_file_rows(void *ptr,bool end) {
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSTextView *view=q.input;
    if(!testing || !q.window.visible || view.editable || !view.selectable || !view.string.length)return false;
    [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
    NSRange first=[view.string lineRangeForRange:NSMakeRange(0,0)];
    NSRange fragment;
    [view.layoutManager lineFragmentRectForGlyphAtIndex:0 effectiveRange:&fragment];
    NSRange chars=[view.layoutManager characterRangeForGlyphRange:fragment actualGlyphRange:NULL];
    BOOL wraps=NSMaxRange(chars)+1<NSMaxRange(first);
    [view scrollRangeToVisible:NSMakeRange(end?view.string.length:0,0)];
    CGFloat height=NSHeight(view.bounds),position=NSMinY(view.visibleRect),visible=NSHeight(view.visibleRect);
    BOOL reached=end?position>0 && NSMaxY(view.visibleRect)+10>=height:position==0;
    fprintf(stderr,"Switch rows height=%.1f visible=%.1f position=%.1f wrapped=%d reached=%d\n",height,visible,position,wraps,reached);
    return wraps && reached && height > visible*2 && visible>100;
}
bool wb_fixture_label_copy(void *ptr,const char *expected){
    NSScrollView *q=(__bridge NSScrollView *)ptr;
    NSTextView *view=q.documentView;
    if(![view isKindOfClass:NSTextView.class])return false;
    if(!testing || !q.window.visible || view.editable || !view.selectable || !view.string.length){
        fprintf(stderr,"Label copy window=%d editable=%d selectable=%d length=%zu\n",q.window.visible,view.editable,view.selectable,(size_t)view.string.length);
        return false;
    }
    NSPasteboard *board=[NSPasteboard pasteboardWithUniqueName];
    NSRange before=view.selectedRange;
    view.selectedRange=NSMakeRange(0,view.string.length);
    BOOL wrote=[view writeSelectionToPasteboard:board types:view.writablePasteboardTypes];
    NSString *value=[board stringForType:NSPasteboardTypeString];
    BOOL ok=wrote && [value isEqualToString:[NSString stringWithUTF8String:expected]];
    fprintf(stderr,"Label copy length=%zu selection=%zu wrote=%d read=%zu matches=%d\n",
        (size_t)view.string.length,(size_t)view.selectedRange.length,wrote,(size_t)value.length,ok);
    view.selectedRange=before;
    [board releaseGlobally];
    return ok;
}
#endif
void wb_label_color(void *ptr,uint32_t rgb){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSColor *color=wbRGB(rgb);
    if(![q.input.textColor isEqual:color])q.input.textColor=color;
}
void wb_message_background(void *ptr,uint32_t rgb){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSColor *color=wbRGB(rgb);
    if(![q.input.backgroundColor isEqual:color]){
        q.backgroundColor=q.input.backgroundColor=color;
    }
}
float wb_field_height(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(q.bounds.size.width<1)return 24;
    [q.input.layoutManager ensureLayoutForTextContainer:q.input.textContainer];
    CGFloat h=[q.input.layoutManager usedRectForTextContainer:q.input.textContainer].size.height;
    CGFloat line=[q.input.layoutManager defaultLineHeightForFont:q.fieldFace];
    if(q.minimumLines>0){
        NSRect suffix=q.input.layoutManager.extraLineFragmentRect;
        if(!NSIsEmptyRect(suffix))h=MAX(h,NSMaxY(suffix));
    }
    return ceil(MIN(MAX(line*MAX(1,q.minimumLines),h),MAX(1,q.lineLimit)*line))+2*q.input.textContainerInset.height;
}
void wb_appearance_field(void *ptr,bool select){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.appearanceField=YES;
    q.plainField=YES;
    [q applyFont];
    q.wantsLayer=YES;
    q.layer.cornerRadius=q.hexColor?1:5;
    q.layer.masksToBounds=YES;
    if(select && !q.input.hasMarkedText)[q.input setSelectedRange:NSMakeRange(0,q.input.string.length)];
}
void wb_query_hex(void *ptr,const char *label){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.hexColor=YES;
    [q applyFont];
    q.input.accessibilityLabel=[NSString stringWithUTF8String:label];
}
void wb_query_accessibility_label(void *ptr,const char *label) {
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.input.accessibilityLabel=[NSString stringWithUTF8String:label];
}
void wb_launcher_pair(void *first,void *second){
    WBQuery *a=(__bridge WBQuery *)first,*b=(__bridge WBQuery *)second;
    a.tabPeer=b;
    b.tabPeer=a;
}
void wb_launcher_command(void *ptr,const char *label){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.launcherCommand=YES;
    q.plainField=YES;
    [q applyFont];
    wb_query_accessibility_label(ptr,label);
}
void wb_launcher_select(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(q.launcherCommand && !q.input.hasMarkedText)
        [q.input setSelectedRange:NSMakeRange(0,q.input.string.length)];
}
void wb_query_help(void *ptr,const char *label){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.input.toolTip=[NSString stringWithUTF8String:label];
}
void wb_set_query(void *ptr,const char *placeholder,const char *value){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.placeholderAttributedString=[[NSAttributedString alloc]
        initWithString:[NSString stringWithUTF8String:placeholder]
        attributes:@{NSForegroundColorAttributeName:(wbHint ?: wbRGB(0xa1aabb))}];
    // Command suggestions replace the shared hint, never the role label.
    if(!q.launcherCommand && q.placeholderAttributedString.length)q.input.accessibilityLabel=q.placeholderAttributedString.string;
    if(value){
        q.stringValue=[NSString stringWithUTF8String:value];
        [q.commands removeAllObjects];
    }
}
int wb_get_query(void *ptr,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if([(NSTextView *)q.input hasMarkedText]) return 0;
    NSString *value=q.input.string ?: q.stringValue;
    NSData *data=[value dataUsingEncoding:NSUTF8StringEncoding];
    receive(output,data.bytes,data.length);
    int command=q.commands.firstObject.intValue;
    if(command) [q.commands removeObjectAtIndex:0];
    return command;
}
void wb_bind_query(void *ptr,void *terminal) {
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.anchor=(__bridge WBTerminal *)terminal;
}
// File search has priority over user-defined terminal bindings, but only
// when the key window is showing a document and focus is outside a terminal.
static BOOL wbFileFind(WBQuery *q,NSEvent *event,NSWindow *key) {
    if(!q.fileFindEnabled || !key || q.projectHost.window!=key || key.attachedSheet ||
       NSApp.modalWindow || event.type!=NSEventTypeKeyDown ||
       (event.window && event.window!=key))return NO;
    NSEventModifierFlags mask=NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagShift|NSEventModifierFlagOption;
    if((event.modifierFlags&mask)!=NSEventModifierFlagCommand ||
       ![event.charactersIgnoringModifiers.lowercaseString isEqual:@"f"])return NO;
    NSResponder *responder=key.firstResponder;
    if([responder isKindOfClass:NSView.class] && ![responder isKindOfClass:NSTextView.class]){
        for(NSView *v=(NSView *)responder;v;v=v.superview)
            if([v isKindOfClass:WBTerminal.class])return NO;
    }
    if(!event.isARepeat)q.fileFindPending=YES;
    return YES;
}
bool wb_poll_file_find(void *ptr,bool enabled){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.fileFindEnabled=enabled;
    BOOL pending=q.fileFindPending;
    q.fileFindPending=NO;
    return enabled && pending;
}
#ifdef WB_FIXTURES
static NSEvent *wbFixtureFindKey(NSWindow *window,BOOL repeat,NSEventModifierFlags extra){
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand|extra timestamp:0 windowNumber:window.windowNumber
        context:nil characters:@"f" charactersIgnoringModifiers:@"f" isARepeat:repeat keyCode:kVK_ANSI_F];
}
// Query the router directly with the test window's real first responder.
// This does not exercise application activation or the system event monitor.
bool wb_fixture_find_route(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSWindow *window=q.projectHost.window;
    if(!testing || !window || !q.fileFindEnabled || q.fileFindPending)return false;
    if(wbFileFind(q,wbFixtureFindKey(window,NO,NSEventModifierFlagControl),window) ||
       wbFileFind(q,wbFixtureFindKey(window,NO,NSEventModifierFlagShift),window) ||
       wbFileFind(q,wbFixtureFindKey(window,NO,NSEventModifierFlagOption),window) || q.fileFindPending)return false;
    for(int n=0;n<8;n++){
        if(!wbFileFind(q,wbFixtureFindKey(window,YES,0),window) || q.fileFindPending)return false;
    }
    return wbFileFind(q,wbFixtureFindKey(window,NO,0),window) && q.fileFindPending;
}
bool wb_fixture_file_find(void *ptr,bool terminal){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSWindow *window=q.projectHost.window;
    if(!testing || !window || !q.fileFindEnabled || q.fileFindPending)return false;
    if(wbFileFind(q,wbFixtureFindKey(window,NO,NSEventModifierFlagShift),window) || wbFileFind(q,wbFixtureFindKey(window,NO,NSEventModifierFlagOption),window))return false;
    if(wbFileFind(q,wbFixtureFindKey(window,YES,0),window)==terminal || q.fileFindPending)return false;
    if(terminal)return !wbFileFind(q,wbFixtureFindKey(window,NO,0),window) && !q.fileFindPending;
    // Send to the test application's local monitor with its actual key window.
    // Never send to a terminal or post events to the system.
    if(!NSApp.active || NSApp.keyWindow!=window || !q.monitor)return false;
    for(int n=0;n<8;n++){
        [NSApp sendEvent:wbFixtureFindKey(window,YES,0)];
        if(q.fileFindPending)return false;
    }
    [NSApp sendEvent:wbFixtureFindKey(window,NO,0)];
    if(q.fileFindPending)fprintf(stderr,"Find AppKit repeats=8 opened=1\n");
    return q.fileFindPending;
}
#endif
void wb_watch_query(void *ptr,void *host,void (^wakeFind)(void)){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.projectHost=(__bridge NSView *)host;
    if(q.monitor) return;
    __weak WBQuery *weak=q;
    q.monitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskFlagsChanged|NSEventMaskKeyDown|NSEventMaskLeftMouseDown|NSEventMaskRightMouseDown|NSEventMaskOtherMouseDown handler:^NSEvent *(NSEvent *event){
        [weak observe:event];
        if(!wbFileFind(weak,event,NSApp.keyWindow))return event;
        if(!event.isARepeat)wakeFind();
        return nil;
    }];
}
void wb_pending_query(void *ptr,const uint8_t *cli,size_t length,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(!q.pending)return;
    NSString *seed=q.pending;
    WBTerminal *term=q.pendingTerminal;
    q.pendingTerminal=nil;
    q.pending=nil;
    NSWindow *window=q.projectHost.window;
    if(!window.isKeyWindow || window.attachedSheet || NSApp.modalWindow)return;
    // Prefer Ghostty's native selection (including Shift-drag). A captured
    // Codex drag paints inverse cells instead, with no Ghostty selection.
    if(!seed.length && term && term.window==window && window.firstResponder==term)
        seed=wbCodexSelection(term,cli,length) ?: @"";
    NSData *data=[seed dataUsingEncoding:NSUTF8StringEncoding allowLossyConversion:YES];
    receive(output,data.bytes,data.length);
}
void *wb_color_well(void) {
    NSColorWell *well=[[NSColorWell alloc] initWithFrame:NSMakeRect(0,0,42,24)];
    well.bordered=YES;
    if(@available(macOS 14.0,*))well.supportsAlpha=NO;
    return (__bridge_retained void *)well;
}
void wb_set_color(void *ptr,uint32_t rgb,bool close) {
    NSColorWell *well=(__bridge NSColorWell *)ptr;
    if(close){[well deactivate];return;}
    well.color=[NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
}
uint32_t wb_get_color(void *ptr) {
    NSColor *color=[((__bridge NSColorWell *)ptr).color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!color)return UINT32_MAX;
    return ((uint32_t)lround(fmin(1,fmax(0,color.redComponent))*255)<<16) |
           ((uint32_t)lround(fmin(1,fmax(0,color.greenComponent))*255)<<8) |
           (uint32_t)lround(fmin(1,fmax(0,color.blueComponent))*255);
}

#ifdef WB_FIXTURES
bool wb_fixture_search_move(void *ptr,bool down){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(!testing || !q.searchPattern || q.input.hasMarkedText || q.window.firstResponder!=q.input)return false;
    [q.input doCommandBySelector:down?@selector(moveDown:):@selector(moveUp:)];
    return q.commands.lastObject.intValue==(down?1:-1);
}
bool wb_fixture_query_return(void *ptr){
    if(!testing)return false;
    WBQuery *q=(__bridge WBQuery *)ptr;
    return q.input.editable && [q textView:q.input doCommandBySelector:@selector(insertNewline:)];
}
bool wb_fixture_filter_arrows(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(!testing || !q.window || q.window.firstResponder!=q.input ||
       q.input.hasMarkedText || !q.input.editable || q.commands.count)return false;
    NSTextView *text=q.input;
    NSString *original=[text.string copy];
    if(!original.length)return false;
    text.selectedRange=NSMakeRange(original.length,0);
    for(int i=0;i<8;i++)[text doCommandBySelector:@selector(moveUp:)];
    BOOL start=NSEqualRanges(text.selectedRange,NSMakeRange(0,0));
    for(int i=0;i<8;i++)[text doCommandBySelector:@selector(moveDown:)];
    BOOL end=NSEqualRanges(text.selectedRange,NSMakeRange(original.length,0));
    [text doCommandBySelector:@selector(cancelOperation:)];
    BOOL immediate=q.commands.count==1 && q.commands.firstObject.intValue==3;
    fprintf(stderr,"Git filter native start=%d end=%d commands=%lu escape=%d\n",
        start,end,(unsigned long)q.commands.count,immediate);
    return start && end && immediate && [original isEqual:text.string];
}
void wb_fixture_shift(void *ptr,void *term,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    if(!testing)return;
    WBQuery *q=(__bridge WBQuery *)ptr;
    WBTerminal *t=(__bridge WBTerminal *)term;
    NSTextView *editor=[[NSTextView alloc] initWithFrame:NSZeroRect];
    editor.string=@"🙂 账户名称 getName()";
    for(NSString *value in @[@"账户名称",@"getName()", @""]){
        editor.selectedRange=value.length?[editor.string rangeOfString:value]:NSMakeRange(0,0);
        for(int i=0;i<4;i++)[q shiftKey:56 down:i%2==0 at:1+i*0.1 responder:editor];
        if(![q.pending isEqual:value])return;
        q.pending=nil;
    }
    NSString *limit=[@"" stringByPaddingToLength:5000 withString:@"a" startingAtIndex:0];
    NSString *emoji=[[limit substringToIndex:4095] stringByAppendingString:@"😀"];
    if(wb_search_seed(limit,NSMakeRange(0,limit.length)).length!=4096 ||
       ![wb_search_seed(emoji,NSMakeRange(0,emoji.length)) isEqual:[[limit substringToIndex:4095] stringByAppendingString:@"\uFFFD"]] ||
       ![wb_search_seed(@"😀abc",NSMakeRange(1,3)) isEqual:@"\uFFFDab"] ||
       wb_search_seed(emoji,NSMakeRange(NSNotFound,10)).length)return;
    [q shiftKey:56 down:YES at:1 responder:t];
    [q shiftKey:0 down:NO at:1.1 responder:t];
    if(q.seed || q.seedTerminal)return;
    [q shiftKey:56 down:YES at:2 responder:t];
    [q shiftKey:56 down:NO at:2.1 responder:t];
    [q shiftKey:56 down:YES at:3 responder:editor];
    if(q.seed || q.seedTerminal)return;
    [q shiftKey:0 down:NO at:3.1 responder:editor];
    for(int i=0;i<4;i++){
        [q shiftKey:i<2?56:60 down:i%2==0 at:1+i*0.1 responder:t];
        if(i==0){
            ghostty_surface_mouse_pos(t.surface,24,24,0);
            ghostty_surface_mouse_button(t.surface,GHOSTTY_MOUSE_PRESS,GHOSTTY_MOUSE_LEFT,0);
            ghostty_surface_mouse_button(t.surface,GHOSTTY_MOUSE_RELEASE,GHOSTTY_MOUSE_LEFT,0);
        }
    }
    NSData *data=[q.pending dataUsingEncoding:NSUTF8StringEncoding];
    if(data)receive(output,data.bytes,data.length);
    q.pending=nil;
}
#endif
void wb_query_enabled(void *ptr,bool enabled){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.input.editable=enabled;
    q.input.selectable=enabled;
}

// Search fields get plain text before terminal-specific key equivalents.
static BOOL wbSearchPaste(WBQuery *q,NSEvent *event,NSWindow *key,NSPasteboard *fixture){
    if(!q || !key || NSApp.modalWindow || event.type!=NSEventTypeKeyDown)return NO;
    NSWindow *sheet=key.sheetParent ? key : key.attachedSheet;
    if(!sheet || !sheet.sheetParent || sheet.attachedSheet || sheet!=q.window ||
       sheet.firstResponder!=q.input || !q.input.editable)return NO;
    NSEventModifierFlags mask=NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagShift|NSEventModifierFlagOption;
    if((event.modifierFlags&mask)!=NSEventModifierFlagCommand ||
       ![event.charactersIgnoringModifiers.lowercaseString isEqual:@"v"])return NO;
    if(fixture)return [q.input readSelectionFromPasteboard:fixture type:NSPasteboardTypeString];
    [q.input pasteAsPlainText:nil];
    return YES;
}
void wb_search_field(void *ptr,bool pattern){
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(q.monitor)return;
    q.searchPattern=pattern;
    q.lineLimit=1;
    // The project search bars already pad both sides of the native line.
    q.input.textContainerInset=NSZeroSize;
    // These fields look like plain inputs but arrows navigate results.
    wbStylePlainField(q);
    [q applyFont];
    __weak WBQuery *weak=q;
    q.monitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *e){
        return wbSearchPaste(weak,e,NSApp.keyWindow,nil)?nil:e;
    }];
}
#ifdef WB_FIXTURES
bool wb_fixture_search_paste(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    NSWindow *sheet=q.window;
    if(!testing || !sheet.sheetParent || !q.monitor || sheet.firstResponder!=q.input)return false;
    NSEvent *(^event)(NSEventModifierFlags)=^NSEvent *(NSEventModifierFlags extra){
        return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand|extra timestamp:0 windowNumber:sheet.windowNumber context:nil characters:@"v" charactersIgnoringModifiers:@"v" isARepeat:NO keyCode:kVK_ANSI_V];
    };
    NSPasteboard *pb=[NSPasteboard pasteboardWithUniqueName];
    [pb setString:@"项目👩‍💻" forType:NSPasteboardTypeString];
    [q.input selectAll:nil];
    BOOL ok=!wbSearchPaste(q,event(NSEventModifierFlagShift),sheet,pb) &&
        wbSearchPaste(q,event(0),sheet.sheetParent,pb) && [q.stringValue isEqual:@"项目👩‍💻"];
    [pb clearContents];
    [pb setString:@"demo" forType:NSPasteboardTypeString];
    [q.input selectAll:nil];
    ok=ok && wbSearchPaste(q,event(0),sheet,pb) && [q.stringValue isEqual:@"demo"];
    [pb releaseGlobally];
    return ok;
}
#endif

bool wb_search_folder(void *ptr,const char *path,const char *title){
    WBQuery *field=(__bridge WBQuery *)ptr;
    NSWindow *window=field.window;
    if(!window.sheetParent || window.attachedSheet || field.choosingFolder)return false;
    field.choosingFolder=YES;
    field.folderChoice=nil;
    NSURL *start=[NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
    NSString *caption=[NSString stringWithUTF8String:title];
    __weak WBQuery *weak=field;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!weak || !window.sheetParent || window.attachedSheet){weak.choosingFolder=NO;return;}
        NSOpenPanel *panel=[NSOpenPanel openPanel];
        panel.title=caption;
        panel.canChooseFiles=NO;
        panel.canChooseDirectories=YES;
        panel.allowsMultipleSelection=NO;
        panel.directoryURL=start;
#ifdef WB_FIXTURES
        // Remote NSOpenPanel can report a new directoryURL while its Open
        // button still selects the previous folder. Set up the disposable
        // starting directory before presenting the sheet, never accept it here.
        if(testing && getenv("WB_SEARCH_CONFIRM") && weak.fixtureFolderTarget)
            panel.directoryURL=[NSURL fileURLWithPath:weak.fixtureFolderTarget isDirectory:YES];
#endif
        [panel beginSheetModalForWindow:window completionHandler:^(NSModalResponse result){
            weak.choosingFolder=NO;
            if(result==NSModalResponseOK && weak.window==window && window.sheetParent){
                weak.folderChoice=panel.URL.URLByStandardizingPath.path;
#ifdef WB_FIXTURES
                if(testing && getenv("WB_SEARCH_TEST"))
                    fprintf(stderr,"Search directory confirmed=%d\n",weak.folderChoice.length>0 &&
                        [weak.folderChoice isEqual:weak.fixtureFolderTarget]);
#endif
            }
#ifdef WB_FIXTURES
            weak.fixtureFolderTarget=nil;
#endif
        }];
    });
    return true;
}
void wb_search_folder_result(void *ptr,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    WBQuery *field=(__bridge WBQuery *)ptr;
    NSData *data=[field.folderChoice dataUsingEncoding:NSUTF8StringEncoding];
    field.folderChoice=nil;
    if(data.length)receive(output,data.bytes,data.length);
}
#ifdef WB_FIXTURES
// Drive the real directory panel on the test sheet. Never accept a directory
// until AppKit reports the exact requested, disposable location.
bool wb_fixture_folder_target(void *ptr,const char *path,bool accept){
    WBQuery *field=(__bridge WBQuery *)ptr;
    NSWindow *child=field.window.attachedSheet;
    if(!testing || !getenv("WB_SEARCH_TEST"))return false;
    NSURL *dir=[NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
    if(!accept && getenv("WB_SEARCH_CONFIRM") && field.window.sheetParent && !field.choosingFolder && !child){
        field.fixtureFolderTarget=dir.URLByStandardizingPath.path;
        return true;
    }
    if(!field.choosingFolder || ![child isKindOfClass:NSOpenPanel.class] || !child.visible)return false;
    NSOpenPanel *panel=(NSOpenPanel *)child;
    if(!panel.canChooseDirectories || panel.canChooseFiles || panel.allowsMultipleSelection)return false;
    if(accept && ![panel.directoryURL.URLByStandardizingPath.path isEqual:dir.URLByStandardizingPath.path])return false;
    if(accept && getenv("WB_SEARCH_CONFIRM")){
        if(![field.fixtureFolderTarget isEqual:dir.URLByStandardizingPath.path])return false;
        fprintf(stderr,"Search directory awaiting actual confirmation\n");
        return true;
    }
    dispatch_async(dispatch_get_main_queue(),^{
        if(field.window.attachedSheet!=panel || !field.choosingFolder)return;
        if(!accept)panel.directoryURL=dir;
        else if([panel.directoryURL.URLByStandardizingPath.path isEqual:dir.URLByStandardizingPath.path]){
            // The unattended test exercises the directory returned by AppKit
            // and cancels the panel. --search-confirm requires actual OK.
            NSString *selection=panel.directoryURL.URLByStandardizingPath.path;
            [panel cancel:nil];
            field.folderChoice=selection;
            fprintf(stderr,"Search directory fixture selected=%d\n",selection.length>0);
        }
    });
    return true;
}
bool wb_fixture_folder_cancel(void *ptr){
    WBQuery *field=(__bridge WBQuery *)ptr;
    NSWindow *panel=field.window.attachedSheet;
    if(!testing || !field.choosingFolder || ![panel isKindOfClass:NSOpenPanel.class])return false;
    NSOpenPanel *picker=(NSOpenPanel *)panel;
    BOOL ok=picker.canChooseDirectories && !picker.canChooseFiles && !picker.allowsMultipleSelection;
    dispatch_async(dispatch_get_main_queue(),^{[picker cancel:nil];});
    return ok;
}
bool wb_fixture_folder_closed(void *ptr){
    WBQuery *field=(__bridge WBQuery *)ptr;
    return testing && !field.choosingFolder && !field.window.attachedSheet && field.window.sheetParent && !field.folderChoice;
}
#endif

void wb_palette_input(void *ptr){
    WBQuery *q=(__bridge WBQuery *)ptr;
    q.commandPalette=YES;
    q.input.textContainer.lineFragmentPadding=0;
    q.drawsBackground=q.contentView.drawsBackground=q.input.drawsBackground=NO;
    [q applyFont];
}
uint32_t wb_keyboard_focus_color(bool dark){
    NSAppearance *appearance=[NSAppearance appearanceNamed:dark?NSAppearanceNameDarkAqua:NSAppearanceNameAqua];
    __block uint32_t rgba=0;
    [appearance performAsCurrentDrawingAppearance:^{
        NSColor *c=[NSColor.keyboardFocusIndicatorColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if(c)rgba=((uint32_t)round(c.redComponent*255)<<24)|((uint32_t)round(c.greenComponent*255)<<16)
                  |((uint32_t)round(c.blueComponent*255)<<8)|(uint32_t)round(c.alphaComponent*255);
    }];
    return rgba;
}
uint32_t wb_system_accent(void){
    NSColor *c=[NSColor.controlAccentColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!c)return 0x007aff;
    return ((uint32_t)round(c.redComponent*255)<<16)|((uint32_t)round(c.greenComponent*255)<<8)|(uint32_t)round(c.blueComponent*255);
}
