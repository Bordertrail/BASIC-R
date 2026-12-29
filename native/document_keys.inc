#import <objc/runtime.h>
// Keep Cmd-C local to the focused AppKit editor or the focused WebKit child.
static BOOL wbDocumentCopy(NSEvent *key, NSWindow *window) {
    NSEventModifierFlags modifiers = NSEventModifierFlagCommand | NSEventModifierFlagShift |
        NSEventModifierFlagControl | NSEventModifierFlagOption;
    if (!window || window.attachedSheet || key.type != NSEventTypeKeyDown ||
        (key.modifierFlags & modifiers) != NSEventModifierFlagCommand ||
        ![key.charactersIgnoringModifiers.lowercaseString isEqual:@"c"]) return NO;
    NSResponder *first = window.firstResponder;
    if (![first isKindOfClass:NSView.class]) return NO;
    for (NSView *v = (NSView *)first; v; v = v.superview) {
        if ([v isKindOfClass:WBSourceView.class] || [v isKindOfClass:WBSearchPreview.class]) {
            NSTextView *text = (NSTextView *)v;
            if (!text.selectedRange.length) return NO;
            [text copy:nil];
            return YES;
        }
        if ([v isKindOfClass:WKWebView.class] &&
            [[(WKWebView *)v navigationDelegate] isKindOfClass:WBPreview.class])
            return [first tryToPerform:@selector(copy:) with:nil];
    }
    return NO;
}
void wb_comment_marker(void *ptr, const char *marker) {
    wb_source(ptr).commentMarker = marker ? [NSString stringWithUTF8String:marker] : nil;
}
typedef struct {
    __unsafe_unretained WBSourceView *editor;
    NSRange lines;
} WBCommentEdit;

extern void wb_toggle_comment(const char *,const uint8_t *,size_t,size_t,size_t,void *,
                              void (*)(void *,const uint8_t *,size_t,size_t,size_t));
static void wbApplyComment(void *context,const uint8_t *bytes,size_t len,size_t start,size_t end) {
    WBCommentEdit *edit = context;
    WBSourceView *editor = edit->editor;
    NSString *text = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
    if (!text || start > end || end > text.length) return;
    [editor breakUndoCoalescing];
    [editor insertText:text replacementRange:edit->lines];
    [editor breakUndoCoalescing];
    editor.selectedRange = NSMakeRange(edit->lines.location + start, end - start);
}
static BOOL wbCommentLines(WBSourceView *editor) {
    if (!editor.commentMarker.length || editor.selectedRanges.count != 1) return NO;
    NSRange selection = editor.selectedRange;
    if (selection.location == NSNotFound) return NO;
    NSRange lines = [editor.string lineRangeForRange:selection];
    NSData *data = [[editor.string substringWithRange:lines] dataUsingEncoding:NSUTF8StringEncoding];
    if (!data) return NO;
    WBCommentEdit edit = {editor, lines};
    wb_toggle_comment(editor.commentMarker.UTF8String, data.bytes, data.length,
                      selection.location-lines.location, NSMaxRange(selection)-lines.location,
                      &edit, wbApplyComment);
    return YES;
}
// Ghostty's performable paste binding can have no menu key equivalent.
// Keep plain Command-V local to the editable first responder, never a shell.
static BOOL wbSourceShortcut(NSEvent *event, NSWindow *window, NSPasteboard *fixture) {
    if (event.type!=NSEventTypeKeyDown || !window || window.attachedSheet || NSApp.modalWindow ||
        (event.window && event.window!=window)) return NO;
    NSEventModifierFlags mask=NSEventModifierFlagCommand|NSEventModifierFlagControl|
        NSEventModifierFlagShift|NSEventModifierFlagOption|NSEventModifierFlagFunction;
    if ((event.modifierFlags&mask)!=NSEventModifierFlagCommand) return NO;
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    BOOL slash = [key isEqual:@"/"] || [key isEqual:@"／"] || (event.keyCode == 44 && [key isEqual:@"、"]);
    if (!slash && ![key isEqual:@"v"]) return NO;
    WBSourceView *editor=(WBSourceView *)window.firstResponder;
    if (![editor isKindOfClass:WBSourceView.class] || !editor.editable ||
        editor.hiddenOrHasHiddenAncestor || editor.hasMarkedText) return NO;
    if (slash) return event.isARepeat ? editor.commentMarker.length > 0 : wbCommentLines(editor);
#ifdef WB_FIXTURES
    if (fixture) return [editor readSelectionFromPasteboard:fixture type:NSPasteboardTypeString];
#else
    (void)fixture;
#endif
    [editor pasteAsPlainText:nil];
    return YES;
}
// Local events only. Consume the matching mouse-up as well, so a cancellation
// cannot also click a control behind the sheet.
static char wbConfigSheetKey,wbOutsideKey;
static __weak NSWindow *wbLaunchWindow;
static id wbOutsideMonitor;
static BOOL wbConsumeUp;
static BOOL wbOutsideClick(NSWindow *window,NSPoint screenPoint){
    if(wbPopoverOutside(window))return YES;
    NSWindow *launcher=wbLaunchWindow;
    if(!window || !NSPointInRect(screenPoint,window.frame))return NO;
    NSWindow *sheet=window.attachedSheet;
    while(sheet.attachedSheet)sheet=sheet.attachedSheet;
    if(sheet.sheetParent && !NSPointInRect(screenPoint,sheet.frame) &&
       [objc_getAssociatedObject(sheet,&wbConfigSheetKey) isEqual:@1]){
        objc_setAssociatedObject(sheet.sheetParent,&wbOutsideKey,@1,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return YES;
    }
    if(!launcher.attachedSheet && launcher.visible && window!=launcher && launcher.isKeyWindow && !NSPointInRect(screenPoint,launcher.frame)
       && !window.parentWindow && !window.sheetParent && window.canBecomeMainWindow){
        objc_setAssociatedObject(launcher,&wbOutsideKey,@2,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return YES;
    }
    return NO;
}
static BOOL wbHandleOutside(NSEvent *e){
    if(e.type==NSEventTypeLeftMouseUp){
        BOOL consume=wbConsumeUp;
        wbConsumeUp=NO;
        return consume;
    }
    wbConsumeUp=wbOutsideClick(e.window,[e.window convertPointToScreen:e.locationInWindow]);
    return wbConsumeUp;
}
int wb_sheet_outside(void *ptr,bool launcher){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window)return 0;
    if(launcher)wbLaunchWindow=window;
    NSInteger result=[objc_getAssociatedObject(window,&wbOutsideKey) integerValue];
    if(result)objc_setAssociatedObject(window,&wbOutsideKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return (int)result;
}
#ifdef WB_FIXTURES
bool wb_fixture_popover_outside(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window || wbActivePopover.anchor.window!=window)return false;
    NSEvent *(^event)(NSEventType)=^NSEvent *(NSEventType type){
        return [NSEvent mouseEventWithType:type location:NSMakePoint(3,NSMidY(window.contentView.bounds))
            modifierFlags:0 timestamp:1 windowNumber:window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1];
    };
    return wbHandleOutside(event(NSEventTypeLeftMouseDown)) && wbHandleOutside(event(NSEventTypeLeftMouseUp)) && !wbConsumeUp;
}
bool wb_fixture_outside(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window.attachedSheet)return false;
    NSPoint location=NSMakePoint(3,NSMidY(window.contentView.bounds));
    NSEvent *(^event)(NSEventType)=^NSEvent *(NSEventType type){
        return [NSEvent mouseEventWithType:type location:location modifierFlags:0 timestamp:1 windowNumber:window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1];
    };
    return wbHandleOutside(event(NSEventTypeLeftMouseDown)) && wbHandleOutside(event(NSEventTypeLeftMouseUp)) && !wbConsumeUp;
}
#endif
extern bool wb_terminal_key_context(void *);
// GPUI normally reserves shortcuts such as Command-F before the native view.
// A terminal key sequence or table gets first refusal for its own bindings.
static BOOL wbActiveTerminalShortcut(NSEvent *e, NSWindow *window) {
    if(e.type!=NSEventTypeKeyDown || !window || window.attachedSheet || NSApp.modalWindow ||
       (e.window && e.window!=window) ||
       !(e.modifierFlags&(NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagFunction)))return NO;
    WBTerminal *v=(WBTerminal *)window.firstResponder;
    if(![v isKindOfClass:WBTerminal.class] || !v.surface || !wbFocused(v) ||
       !wb_terminal_key_context((__bridge void *)v))return NO;
    // A Command equivalent in the active table must win before GPUI's
    // workspace menu moves focus and commits the terminal's marked text.
    // Leave candidate navigation and non-Command input to the input method.
    if(v.hasMarkedText && !(e.modifierFlags & NSEventModifierFlagCommand))return NO;
    return [v terminalEquivalent:e];
}
static id wbCopyMonitor, wbSheetObserver;
// Track only the selected member of each visible native tab group. A hidden
// app can also contain intentionally hidden quick terminals and sheet hosts.
static NSPointerArray *wbHiddenWindows;
static __weak NSWindow *wbHiddenKey;
static id wbWillHide,wbDidActivate,wbHiddenClosed,wbMainChanged;
static __weak NSWindow *wbLastTerminalMain;
static void wbRememberMainTerminal(NSWindow *window);
static void wbForgetHidden(void){
    wbHiddenWindows=nil;
    wbHiddenKey=nil;
}
static void wbRememberVisible(void){
    wbHiddenKey=NSApp.keyWindow;
    wbHiddenWindows=[NSPointerArray weakObjectsPointerArray];
    for(NSWindow *w in NSApp.orderedWindows){
        if(!w.visible || w.miniaturized || (w.styleMask&NSWindowStyleMaskFullScreen))continue;
        NSWindow *selected=w.tabGroup.selectedWindow ?: w;
        if(![wbHiddenWindows.allObjects containsObject:selected])
            [wbHiddenWindows addPointer:(__bridge void *)selected];
    }
}
static void wbRevealHidden(void){
    NSArray *visible=wbHiddenWindows.allObjects;
    NSWindow *key=wbHiddenKey;
    wbForgetHidden();
    [NSApp activateIgnoringOtherApps:YES];
    for(NSWindow *w in visible.reverseObjectEnumerator)
        if(!w.miniaturized && !(w.styleMask&NSWindowStyleMaskFullScreen))
            [w orderFrontRegardless];
    if(key && [visible containsObject:key] && !key.miniaturized)[key makeKeyWindow];
}

static void wbDocumentKeysStart(void) {
    NSNotificationCenter *center=NSNotificationCenter.defaultCenter;
    wbWillHide=[center addObserverForName:NSApplicationWillHideNotification object:NSApp queue:nil usingBlock:^(NSNotification *n){
        wbRememberVisible();
    }];
    wbDidActivate=[center addObserverForName:NSApplicationDidBecomeActiveNotification object:NSApp queue:nil usingBlock:^(NSNotification *n){
        wbForgetHidden();
    }];
    wbMainChanged=[center addObserverForName:NSWindowDidBecomeMainNotification object:nil queue:nil usingBlock:^(NSNotification *n){
        wbRememberMainTerminal(n.object);
    }];
    wbHiddenClosed=[center addObserverForName:NSWindowWillCloseNotification object:nil queue:nil usingBlock:^(NSNotification *n){
        if(wbLastTerminalMain==n.object)wbLastTerminalMain=nil;
        if(wbHiddenKey==n.object)wbHiddenKey=nil;
        for(NSUInteger i=wbHiddenWindows.count;i>0;i--)
            if([wbHiddenWindows pointerAtIndex:i-1]==(__bridge void *)n.object)
                [wbHiddenWindows removePointerAtIndex:i-1];
    }];
    wbOutsideMonitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown|NSEventMaskLeftMouseUp|NSEventMaskScrollWheel handler:^NSEvent *(NSEvent *e){
        if(e.type==NSEventTypeScrollWheel){
            if(!(e.modifierFlags & NSEventModifierFlagCommand))return e;
            NSWindow *window=e.window;
            NSPoint p=e.locationInWindow;
            // Windowless scroll events use screen coordinates. Only route to
            // the topmost window at that point when it belongs to this app.
            if(!window){
                NSInteger number=[NSWindow windowNumberAtPoint:p belowWindowWithWindowNumber:0];
                window=[NSApp windowWithWindowNumber:number];
                if(!window)return e;
                p=[window convertPointFromScreen:p];
            }
            return wbPictureWheel(window,p,e)?nil:e;
        }
        return wbHandleOutside(e)?nil:e;
    }];
    wbCopyMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown|NSEventMaskKeyUp handler:^NSEvent *(NSEvent *e) {
        // AppKit can swallow releases of command shortcuts. Only pair the
        // presses delivered to this terminal. GPUI retains its own shortcuts.
        if(e.type==NSEventTypeKeyUp){
            NSWindow *window=NSApp.keyWindow;
            WBTerminal *v=(WBTerminal *)window.firstResponder;
            if((e.modifierFlags & NSEventModifierFlagCommand) && [v isKindOfClass:WBTerminal.class] &&
               !window.attachedSheet && wbFocused(v) && [v.commandPresses containsIndex:e.keyCode]){
                [v keyUp:e];
                return nil;
            }
            return e;
        }
        return wbActiveTerminalShortcut(e,NSApp.keyWindow) || wbDocumentCopy(e, NSApp.keyWindow) ||
            wbSourceShortcut(e, NSApp.keyWindow, nil) ? nil : e;
    }];
    wbSheetObserver = [NSNotificationCenter.defaultCenter addObserverForName:NSWindowWillBeginSheetNotification
        object:nil queue:nil usingBlock:^(NSNotification *note) {
            __weak NSWindow *parent = note.object;
            // AppKit posts the notification before attaching the sheet.
            dispatch_async(dispatch_get_main_queue(), ^{
                for (NSWindow *sheet in parent.sheets)
                    sheet.preventsApplicationTerminationWhenModal = NO;
            });
        }];
}
static void wbDocumentKeysStop(void) {
    wbForgetHidden();
    if(wbWillHide)[NSNotificationCenter.defaultCenter removeObserver:wbWillHide];
    if(wbDidActivate)[NSNotificationCenter.defaultCenter removeObserver:wbDidActivate];
    if(wbHiddenClosed)[NSNotificationCenter.defaultCenter removeObserver:wbHiddenClosed];
    if(wbMainChanged)[NSNotificationCenter.defaultCenter removeObserver:wbMainChanged];
    wbLastTerminalMain=nil;
    wbWillHide=wbDidActivate=wbHiddenClosed=wbMainChanged=nil;
    if(wbOutsideMonitor)[NSEvent removeMonitor:wbOutsideMonitor];
    wbOutsideMonitor=nil;
    wbLaunchWindow=nil;
    wbConsumeUp=NO;
    if (wbCopyMonitor) [NSEvent removeMonitor:wbCopyMonitor];
    if (wbSheetObserver) [NSNotificationCenter.defaultCenter removeObserver:wbSheetObserver];
    wbCopyMonitor = nil;
    wbSheetObserver = nil;
}
#ifdef WB_FIXTURES
bool wb_fixture_history_arrow(void *ptr, bool up, unsigned count, bool shift){
    NSView *host=(__bridge NSView *)ptr;
    NSWindow *window=host.window;
    if(!testing || !getenv("WB_HISTORY_TEST") || !getenv("WB_HISTORY_ARROWS") ||
       !window.keyWindow || !NSApp.active || count==0 || count>12)return false;
    // Wait until GPUI releases its application borrow. Never post globally.
    dispatch_async(dispatch_get_main_queue(),^{
        unichar scalar=up ? NSUpArrowFunctionKey : NSDownArrowFunctionKey;
        NSString *key=[NSString stringWithCharacters:&scalar length:1];
        NSEventModifierFlags flags=NSEventModifierFlagFunction|NSEventModifierFlagNumericPad;
        if(shift)flags|=NSEventModifierFlagShift;
        for(unsigned i=0;i<=count;i++){
            if(host.window!=window || !window.keyWindow || !NSApp.active)return;
            NSEvent *event=[NSEvent keyEventWithType:i==count?NSEventTypeKeyUp:NSEventTypeKeyDown
                location:NSZeroPoint modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:window.windowNumber context:nil characters:key charactersIgnoringModifiers:key
                isARepeat:i>0 && i<count keyCode:up?126:125];
            [NSApp sendEvent:event];
        }
        fprintf(stderr,"History AppKit up=%d count=%u shift=%d released=1\n",up,count,shift);
    });
    return true;
}
@interface WBCopyFixture : WBSourceView
@property(nonatomic,copy) NSString *copied;
@end
@implementation WBCopyFixture
- (void)copy:(id)sender { self.copied = [self.string substringWithRange:self.selectedRange]; }
@end
bool wb_fixture_comment(void *ptr) {
    WBSourceView *text = wb_source(ptr);
    NSWindow *window = text.window;
    if (!testing || !window || ![text.commentMarker isEqual:@"#"] ||
        ![window makeFirstResponder:text]) return false;
    NSEvent *slash = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand timestamp:1 windowNumber:window.windowNumber
        context:nil characters:@"/" charactersIgnoringModifiers:@"/" isARepeat:NO keyCode:44];
    uint64_t before = text.revision;
    if (window.keyWindow) {
        [NSApp sendEvent:slash];
        fprintf(stderr,"Source comment route=AppKit\n");
    } else {
        wbSourceShortcut(slash,window,nil);
        fprintf(stderr,"Source comment route=background-editor\n");
    }
    return text.revision > before;
}
static BOOL wbCommentProbe(WBSourceView *text, NSWindow *window) {
    NSEvent *(^key)(NSEventModifierFlags) = ^NSEvent *(NSEventModifierFlags extra) {
        return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand|extra timestamp:1 windowNumber:window.windowNumber
            context:nil characters:@"/" charactersIgnoringModifiers:@"/" isARepeat:NO keyCode:44];
    };
    NSEvent *slash = key(0);
    NSString *before = @"  A=中文😀\r\nB=2\r\nKEEP=3";
    NSString *after = @"  # A=中文😀\r\n# B=2\r\nKEEP=3";
    text.richText = NO;
    text.allowsUndo = YES;
    text.string = before;
    text.commentMarker = @"#";
    text.editable = NO;
    if (wbSourceShortcut(slash,window,nil)) return NO;
    text.editable = YES;
    if (wbSourceShortcut(key(NSEventModifierFlagShift),window,nil)) return NO;
    text.selectedRange = NSMakeRange(0,[before rangeOfString:@"KEEP"].location);
    [text.undoManager removeAllActions];
    [text.undoManager beginUndoGrouping];
    BOOL handled = wbSourceShortcut(slash,window,nil);
    [text.undoManager endUndoGrouping];
    if (!handled || ![text.string isEqual:after] || !text.undoManager.canUndo ||
        NSMaxRange(text.selectedRange) != [after rangeOfString:@"KEEP"].location) return NO;
    [text.undoManager undo];
    if (![text.string isEqual:before]) return NO;
    [text.undoManager redo];
    if (![text.string isEqual:after]) return NO;
    text.selectedRange = NSMakeRange(0,[after rangeOfString:@"KEEP"].location);
    if (!wbSourceShortcut(slash,window,nil) || ![text.string isEqual:before]) return NO;
    text.selectedRange = NSMakeRange([before rangeOfString:@"B=2"].location+1,0);
    if (!wbSourceShortcut(slash,window,nil) || ![text.string containsString:@"# B=2"] ||
        !wbSourceShortcut(slash,window,nil) || ![text.string isEqual:before]) return NO;
    text.commentMarker = nil;
    if (wbSourceShortcut(slash,window,nil)) return NO;
    fprintf(stderr,"Source comment single=true multiple=true undo=true redo=true readonly=true crlf=true\n");
    return YES;
}
static bool wbCopyProbe(void) {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,300,150)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    WBCopyFixture *text = [[WBCopyFixture alloc] initWithFrame:window.contentView.bounds];
    window.contentView = text;
    [window makeFirstResponder:text];
    text.string = @"## 中文选区";
    NSEvent *(^key)(NSEventModifierFlags) = ^NSEvent *(NSEventModifierFlags flags) {
        return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
            timestamp:1 windowNumber:window.windowNumber context:nil characters:@"c"
            charactersIgnoringModifiers:@"c" isARepeat:NO keyCode:8];
    };
    NSEvent *copy = key(NSEventModifierFlagCommand);
    text.selectedRange = NSMakeRange(0,0);
    BOOL ok = !wbDocumentCopy(copy,window);
    text.selectedRange = NSMakeRange(3,4);
    ok = ok && !wbDocumentCopy(key(NSEventModifierFlagCommand | NSEventModifierFlagShift),window)
        && !text.copied && wbDocumentCopy(copy,window) && [text.copied isEqual:@"中文选区"];
    ok = ok && wbCommentProbe(text, window);
    NSTextView *other = [[NSTextView alloc] initWithFrame:text.bounds];
    window.contentView = other;
    [window makeFirstResponder:other];
    ok = ok && !wbDocumentCopy(copy,window);
    [window close];
    if (ok) fprintf(stderr,"Document copy=true focused=true empty=false shifted=false\n");
    return ok;
}
#endif
