static char wbBellTitleKey;
void wb_mark_bell_title(void *ptr,bool bell){
    objc_setAssociatedObject([(__bridge NSView *)ptr window],&wbBellTitleKey,@(bell),OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
// Match the tab through its actual AppKit accessory, so a reordered or
// overflowed tab cannot borrow the next tab's field editor.
static NSView *wbTabButton(NSWindow *window){
    for(NSView *v=window.tab.accessoryView;v;v=v.superview)
        if([NSStringFromClass(v.class) isEqual:@"NSTabButton"])return v;
    return nil;
}
@interface WBInlineTab:NSObject<NSTextFieldDelegate>
@property(nonatomic,weak) WBTabStyle *style;
@property(nonatomic,weak) NSResponder *previous;
@property(nonatomic,strong) NSTextField *field;
@property(nonatomic,strong) NSArray<NSView *> *hidden;
@property(nonatomic,copy) NSArray *order;
- (void)finish:(BOOL)commit;
@end
static WBInlineTab *wbEditingTab;
@implementation WBInlineTab
- (void)finish:(BOOL)commit {
    if(!self.field)return;
    NSTextField *field=self.field;
    self.field=nil;
    field.delegate=nil;
    NSWindow *window=field.window;
    WBTabStyle *style=self.style;
    if(commit && style.owner && [self.order isEqual:wbTabOrder(style.owner)])
        style.editedTitle=field.currentEditor.string ?: field.stringValue;
    if(field.currentEditor && window.firstResponder==field.currentEditor)
        [window makeFirstResponder:nil];
    [field removeFromSuperview];
    for(NSView *v in self.hidden)v.hidden=NO;
    NSResponder *previous=self.previous;
    if(wbEditingTab==self)wbEditingTab=nil;
    if(previous && (!window.firstResponder || window.firstResponder==window) &&
       [previous isKindOfClass:NSView.class] && ((NSView *)previous).window==window)
        [window makeFirstResponder:previous];
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)selector {
    if(control!=self.field || view.hasMarkedText)return NO;
    if(selector==@selector(cancelOperation:) || selector==@selector(insertNewline:)){
        [self finish:selector==@selector(insertNewline:)];
        return YES;
    }
    return NO;
}
- (void)controlTextDidEndEditing:(NSNotification *)note {
    if(note.object==self.field)[self finish:YES];
}
@end
static void wbTabLabels(NSView *v,NSMutableArray *labels){
    for(NSView *child in v.subviews){
        if(child.hidden)continue;
        if([child isKindOfClass:NSTextField.class])[labels addObject:child];
        else wbTabLabels(child,labels);
    }
}
static BOOL wbBeginInlineTab(WBTabStyle *style){
    NSWindow *target=style.owner;
    NSView *button=wbTabButton(target);
    if(!button.window || button.hiddenOrHasHiddenAncestor || NSWidth(button.bounds)<32)return NO;
    [wbEditingTab finish:YES];
    WBInlineTab *editing=[WBInlineTab new];
    editing.style=style;
    editing.previous=button.window.firstResponder;
    editing.order=wbTabOrder(target);
    NSMutableArray<NSTextField *> *labels=[NSMutableArray array];
    wbTabLabels(button,labels);
    NSTextField *source=nil;
    for(NSTextField *v in labels){
        if(v==style.label)continue;
        if(!source || [v.stringValue isEqual:target.title])source=v;
    }
    if(!source)return NO;
    NSTextField *field=[NSTextField new];
    NSString *title=target.title ?: @"";
    if([objc_getAssociatedObject(target,&wbBellTitleKey) boolValue] && [title hasPrefix:@"🔔 "])
        title=[title substringFromIndex:@"🔔 ".length];
    field.stringValue=title;
    field.alignment=source.alignment;
    field.font=source.font;
    field.textColor=source.textColor;
    field.bordered=NO;
    field.bezeled=NO;
    field.drawsBackground=NO;
    field.focusRingType=NSFocusRingTypeNone;
    field.usesSingleLineMode=YES;
    field.cell.scrollable=YES;
    field.lineBreakMode=NSLineBreakByClipping;
    field.delegate=editing;
    CGFloat height=MAX(NSHeight(source.bounds),field.intrinsicContentSize.height);
    field.frame=NSMakeRect(6,NSMidY(button.bounds)-height/2,NSWidth(button.bounds)-12,height);
    field.autoresizingMask=NSViewWidthSizable|NSViewMinYMargin|NSViewMaxYMargin;
    editing.hidden=labels;
    editing.field=field;
    wbEditingTab=editing;
    for(NSView *v in labels)v.hidden=YES;
    [button addSubview:field];
    dispatch_async(dispatch_get_main_queue(),^{
        if(wbEditingTab!=editing)return;
        if(!field.window || ![field.window makeFirstResponder:field]){[editing finish:NO];return;}
        [field.currentEditor selectAll:nil];
    });
    return YES;
}
static void wbWatchTabClicks(void){
    [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown handler:^NSEvent *(NSEvent *event){
        if(event.clickCount!=2)return event;
        NSWindow *window=NSApp.keyWindow;
        if(!wbTabStyle(window) || window.attachedSheet)return event;
        for(NSWindow *target in window.tabbedWindows){
            NSView *button=wbTabButton(target);
            if(!button.window || button.hiddenOrHasHiddenAncestor ||
               (event.window!=window && event.window!=button.window))continue;
            NSPoint screen=[event.window convertPointToScreen:event.locationInWindow];
            NSPoint point=[button convertPoint:[button.window convertPointFromScreen:screen] fromView:nil];
            if(!NSPointInRect(point,button.bounds))continue;
            if(wbEditingTab.field.superview==button && NSPointInRect(point,wbEditingTab.field.frame))return event;
            WBTabStyle *style=wbTabStyle(target);
            if(!style)return event;
            style.snapshot=wbTabOrder(target);
            [style rename];
            return nil;
        }
        return event;
    }];
}
void wb_take_inline_title(void *ptr,void *out,HistoryReceive receive){
    WBTabStyle *style=wbTabStyle([(__bridge NSView *)ptr window]);
    if(!style.editedTitle)return;
    NSData *data=[style.editedTitle dataUsingEncoding:NSUTF8StringEncoding];
    style.editedTitle=nil;
    receive(out,data.bytes,data.length);
}
#ifdef WB_FIXTURES
bool wb_test_inline_title(void *ptr,int stage){
    NSWindow *current=[(__bridge NSView *)ptr window];
    NSWindow *target=current.tabbedWindows.firstObject;
    WBTabStyle *style=wbTabStyle(target);
    if(!style || !testing || current==target)return false;
    if(stage==11 || stage==15){
        NSView *button=wbTabButton(target);
        fprintf(stderr,"Inline button=%d visible=%d stage=%d\n",button!=nil,button!=nil&&!button.hiddenOrHasHiddenAncestor,stage);
        if(!button){
            for(NSView *v=target.tab.accessoryView;v;v=v.superview)
                fprintf(stderr,"Inline parent=%s\n",NSStringFromClass(v.class).UTF8String);
            return false;
        }
        return wbBeginInlineTab(style);
    }
    if(stage==19)return !wbEditingTab && [target.title isEqual:@"标签 🧰"] && ![current.title isEqual:target.title];
    if(!wbEditingTab || wbEditingTab.style!=style || !wbEditingTab.field.currentEditor)return false;
    NSTextView *input=(NSTextView *)wbEditingTab.field.currentEditor;
    [input setSelectedRange:NSMakeRange(0,input.string.length)];
    [input insertText:stage==13?@"标签 🧰":@"取消" replacementRange:input.selectedRange];
    return [wbEditingTab control:wbEditingTab.field textView:input doCommandBySelector:stage==13?@selector(insertNewline:):@selector(cancelOperation:)];
}
#endif
