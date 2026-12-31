// Source text I/O and task log updates. AppKit ranges use UTF-16, buffers crossing the Rust boundary use UTF-8.
static void wbAddLocationLinks(NSMutableAttributedString *storage,const size_t *pairs,size_t count,size_t kept){
    for(size_t i=0;i<count;i++){
        size_t a=pairs[2*i],length=pairs[2*i+1];
        if(a>storage.length || length>storage.length-a || !length)continue;
        [storage addAttribute:NSLinkAttributeName value:@(kept+i+1) range:NSMakeRange(a,length)];
    }
}
void wb_task_links(void *ptr,const size_t *pairs,size_t count){
    WBSourceView *view=wb_source(ptr);
    view.taskLog=YES;
    if(view.diffStyle)wbLocationStyle(view,view.textColor);
    view.taskLink=0;
    view.enclosingScrollView.rulersVisible=NO;
    [view.textStorage beginEditing];
    [view.textStorage removeAttribute:NSLinkAttributeName range:NSMakeRange(0,view.string.length)];
    wbAddLocationLinks(view.textStorage,pairs,count,0);
    [view.textStorage endEditing];
    [view scrollRangeToVisible:NSMakeRange(view.string.length,0)];
}
// Refresh a running task while the reader may be selecting or scrolling.
// Both the link ranges supplied by Rust and the AppKit selection use UTF-16.
void wb_task_output(void *ptr,size_t offset,size_t kept,const uint8_t *data,size_t len,const size_t *pairs,size_t count){
    WBSourceView *view=wb_source(ptr);
    NSScrollView *scroll=view.enclosingScrollView;
    if(!view.taskOutput){
        view.taskLog=YES;
        view.taskOutput=YES;
        wbWideTextView(view,NSMakeSize(3,5));
        view.allowsUndo=NO;
        wbLocationStyle(view,view.textColor);
    }
    NSString *text=[[NSString alloc] initWithBytes:data length:len encoding:NSUTF8StringEncoding];
    if(!text)return;
    NSFont *font=view.documentFace ?: view.font;
    NSColor *ink=wbEditorForeground ?: wbRGB(0xe1e5ef);
    NSMutableAttributedString *content=[[NSMutableAttributedString alloc] initWithString:text
        attributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:ink}];
    wbAddLocationLinks(content,pairs,count,kept);
    NSRange selection=view.selectedRange;
    NSPoint origin=scroll.contentView.bounds.origin;
    view.taskLink=0;
    if(offset>view.textStorage.length)return;
    [view.textStorage replaceCharactersInRange:NSMakeRange(offset,view.textStorage.length-offset)
                       withAttributedString:content];
    NSUInteger length=view.textStorage.length;
    selection.location=MIN(selection.location,length);
    selection.length=MIN(selection.length,length-selection.location);
    [view setSelectedRange:selection];
    wbRestoreTaskViewport(view,origin);
}
#ifdef WB_FIXTURES
bool wb_fixture_task_log(void *ptr,int action){
    WBSourceView *v=wb_source(ptr);
    NSScrollView *scroll=v.enclosingScrollView;
    if(action<0 && testing){
        fprintf(stderr,"Task host attached=%d hidden=%d interactive=%d selectable=%d editable=%d wide=%d wrap=%d scrollers=%d autohide=%d ruler=%d background=%d,%d origin=%s clip=%s frame=%s inset=%s\n",
            v.window!=nil,v.isHiddenOrHasHiddenAncestor,v.taskOutput,v.isSelectable,v.isEditable,v.isHorizontallyResizable,
            v.textContainer.widthTracksTextView,scroll.hasHorizontalScroller,scroll.autohidesScrollers,scroll.rulersVisible,
            scroll.drawsBackground,v.drawsBackground,NSStringFromPoint(scroll.contentView.bounds.origin).UTF8String,
            NSStringFromSize(scroll.contentSize).UTF8String,NSStringFromSize(v.frame.size).UTF8String,
            NSStringFromSize(v.textContainerInset).UTF8String);
    }
    if(!testing || !v.window || !v.taskOutput || v.isHiddenOrHasHiddenAncestor ||
        !v.isSelectable || v.isEditable || !v.isHorizontallyResizable || v.textContainer.widthTracksTextView ||
        !scroll.hasHorizontalScroller || !scroll.autohidesScrollers || scroll.rulersVisible ||
        scroll.drawsBackground || v.drawsBackground || !NSEqualSizes(v.textContainerInset,NSMakeSize(3,5)))return false;
    NSRange selected=[v.string rangeOfString:@"选区😀"];
    NSRange file=[v.string rangeOfString:@"src/记录.ts:3:5"];
    if(selected.location==NSNotFound || file.location==NSNotFound)return false;
    NSRange span;
    // Fallback fonts split Chinese filenames into several attribute runs.
    // Inspect the longest contiguous link, independent of the glyph faces.
    id link=[v.textStorage attribute:NSLinkAttributeName atIndex:file.location longestEffectiveRange:&span inRange:NSMakeRange(0,v.string.length)];
    if(action<0){
        fprintf(stderr,"Task link present=%d range=%s expected=%s hand=%d line=%d color=%d\n",
            [link isEqual:@1],NSStringFromRange(span).UTF8String,NSStringFromRange(file).UTF8String,
            [v.linkTextAttributes[NSCursorAttributeName] isEqual:NSCursor.pointingHandCursor],
            [v.linkTextAttributes[NSUnderlineStyleAttributeName] isEqual:@(NSUnderlineStyleSingle)],
            [v.linkTextAttributes[NSForegroundColorAttributeName] isEqual:v.textColor]);
        return false;
    }
    if(![link isEqual:@1] || !NSEqualRanges(span,file) ||
        ![v.linkTextAttributes[NSUnderlineStyleAttributeName] isEqual:@(NSUnderlineStyleSingle)] ||
        ![v.linkTextAttributes[NSCursorAttributeName] isEqual:NSCursor.pointingHandCursor] ||
        ![v.linkTextAttributes[NSForegroundColorAttributeName] isEqual:v.textColor])return false;
    if(action==1){
        [v setSelectedRange:selected];
        [scroll.contentView scrollToPoint:NSMakePoint(130,420)];
        [scroll reflectScrolledClipView:scroll.contentView];
    }
    NSPoint origin=scroll.contentView.bounds.origin;
    if(action==0)return NSEqualPoints(origin,NSZeroPoint);
    fprintf(stderr,"Task viewport phase=%d origin=%s selection=%s size=%s\n",
            action,NSStringFromPoint(origin).UTF8String,NSStringFromRange(v.selectedRange).UTF8String,
            NSStringFromSize(v.frame.size).UTF8String);
    if(!NSEqualRanges(v.selectedRange,selected) || !NSEqualPoints(origin,NSMakePoint(130,420)))return false;
    if(action==3){
        [v scrollRangeToVisible:file];
        [v clickedOnLink:link atIndex:file.location];
        return v.taskLink==1;
    }
    return true;
}
bool wb_click_header(void *ptr){
    WBSourceView *v=wb_source(ptr);
    NSRange r=[v.string rangeOfString:@"@@ -"];
    if(!testing || !v.window || r.location==NSNotFound)return false;
    NSRange span;
    id link=[v.textStorage attribute:NSLinkAttributeName atIndex:r.location effectiveRange:&span];
    if(!link || span.location!=r.location || span.length<6)return false;
    [v clickedOnLink:link atIndex:r.location];
    return v.taskLink!=0;
}
#endif
size_t wb_take_link(void *ptr){
    WBSourceView *view=wb_source(ptr);
    NSUInteger link=view.taskLink;
    view.taskLink=0;
    return link;
}
bool wb_edit_probe(void *ptr) {
    WBSourceView *text=wb_source(ptr);
    if(!testing || !text.isEditable || !text.window) return false;
    [text insertText:@"修改😀" replacementRange:NSMakeRange(0,text.string.length)];
#ifdef WB_FIXTURES
    // A timer-driven edit doesn't finish a user event. When the display
    // sleeps, AppKit may otherwise coalesce two independent test inputs.
    // Wake this application's own event loop without sending a key or
    // modifying the editor's undo groups.
    const char *scenario=getenv("WB_CATALOG_TEST");
    if(scenario && !strcmp(scenario,"window-find")){
        NSEvent *wake=[NSEvent otherEventWithType:NSEventTypeApplicationDefined
            location:NSZeroPoint modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:text.window.windowNumber context:nil subtype:0 data1:0 data2:0];
        [NSApp postEvent:wake atStart:NO];
        fprintf(stderr,"Source history event boundary\n");
    }
#endif
    return [text.string isEqualToString:@"修改😀"];
}
void wb_project_editor(void *ptr) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    scroll.autohidesScrollers=YES;
    scroll.clipsToBounds=YES;
    [wb_source(ptr) enableCaretBand];
    [(WBLineRuler *)scroll.verticalRulerView observeStorage:wb_source(ptr).textStorage];
}
void wb_editable(void *ptr, bool enabled) {
    wb_source(ptr).editable=enabled;
}
uint64_t wb_revision(void *ptr) {
    return wb_source(ptr).revision;
}
bool wb_composing(void *ptr) {
    return wb_source(ptr).hasMarkedText;
}
size_t wb_text_length(void *ptr) {
    return wb_source(ptr).textStorage.length;
}
#include "source_utf8.inc"
size_t wb_copy_source(void *ptr,uint8_t *buf,size_t capacity) {
    return wbCopyBoundedUTF8(wb_source(ptr).string,buf,capacity);
}
bool wb_matches_source(void *ptr,const uint8_t *expected,size_t size,size_t length) {
    return wbSourceMatchesText(wb_source(ptr).string,expected,size,length);
}
void wb_read_source(void *ptr, void *context, void (*receive)(void *,const unsigned char *,size_t)) {
    NSData *data=[wb_source(ptr).string dataUsingEncoding:NSUTF8StringEncoding];
    if(data) receive(context,data.bytes,data.length);
}
void *wb_editor(void) {
    NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,640,360)];
    scroll.hasVerticalScroller=YES;
    WBSourceView *text=[[WBSourceView alloc] initWithFrame:scroll.bounds];
    text.allowsUndo=YES;
    text.usesFindBar=YES;
    text.incrementalSearchingEnabled=YES;
    text.automaticQuoteSubstitutionEnabled=NO;
    text.automaticDashSubstitutionEnabled=NO;
    text.automaticTextReplacementEnabled=NO;
    text.automaticSpellingCorrectionEnabled=NO;
    text.verticallyResizable=YES;
    text.autoresizingMask=NSViewWidthSizable;
    text.textContainer.widthTracksTextView=YES;
    text.textContainerInset=NSMakeSize(8,7);
    text.richText=NO;
    text.editable=NO;
    text.selectable=YES;
    if(!wbEditors)wbEditors=[NSHashTable weakObjectsHashTable];
    [wbEditors addObject:text];
    scroll.documentView=text;
    wbApplyEditorStyle(text);
    NSClipView *clip=scroll.contentView;
    clip.postsBoundsChangedNotifications=YES;
    clip.postsFrameChangedNotifications=YES;
    for(NSNotificationName notification in @[NSViewBoundsDidChangeNotification,NSViewFrameDidChangeNotification]){
        [NSNotificationCenter.defaultCenter addObserver:text selector:@selector(viewportChanged:) name:notification object:clip];
    }
    WBLineRuler *ruler=[[WBLineRuler alloc] initWithScrollView:scroll orientation:NSVerticalRuler];
    // The ruler can receive a dirty rect covering the entire clip view.
    ruler.clipsToBounds=YES;
    ruler.clientView=text;
    scroll.verticalRulerView=ruler;
    scroll.hasVerticalRuler=YES;
    scroll.rulersVisible=YES;
    [ruler rebuild];
    return (__bridge_retained void *)scroll;
}
