// A read-only text surface inside the GPUI search preview. The Rust side
// supplies verified spans, line numbers and the selected line.
@interface WBSearchPreview : NSTextView
@property NSRange hitRow;
#ifdef WB_FIXTURES
@property(nonatomic,strong) NSPasteboard *fixtureBoard;
#endif
- (BOOL)copySelectionTo:(NSPasteboard *)board;
@end
@implementation WBSearchPreview
- (BOOL)copySelectionTo:(NSPasteboard *)board{
    NSRange selection=self.selectedRange;
    if(!selection.length || NSMaxRange(selection)>self.string.length)return NO;
    NSString *value=[self.string substringWithRange:selection];
    [board clearContents];
    return [board setString:value forType:NSPasteboardTypeString];
}
- (void)copy:(id)sender {
#ifdef WB_FIXTURES
    if(self.fixtureBoard) { [self copySelectionTo:self.fixtureBoard]; return; }
#endif
    [self copySelectionTo:NSPasteboard.generalPasteboard];
}
- (void)drawViewBackgroundInRect:(NSRect)rect {
    [super drawViewBackgroundInRect:rect];
    if(!_hitRow.length || NSMaxRange(_hitRow)>self.string.length)return;
    NSLayoutManager *manager=self.layoutManager;
    NSRange glyphs=[manager glyphRangeForCharacterRange:_hitRow actualCharacterRange:NULL];
    NSRect line=[manager boundingRectForGlyphRange:glyphs inTextContainer:self.textContainer];
    line.origin.y+=self.textContainerOrigin.y;
    line.origin.x=self.textContainerInset.width;
    line.size.width=MAX(0,self.bounds.size.width-2*self.textContainerInset.width);
    [[(wbForeground ?: NSColor.textColor) colorWithAlphaComponent:0.13] setFill];
    NSRectFillUsingOperation(NSIntersectionRect(rect,line),NSCompositingOperationSourceOver);
}
@end
void *wb_search_preview(void){
    NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,320,120)];
    scroll.drawsBackground=NO;
    scroll.hasVerticalScroller=YES;
    scroll.hasHorizontalScroller=YES;
    scroll.autohidesScrollers=YES;
    WBSearchPreview *view=[[WBSearchPreview alloc] initWithFrame:scroll.contentView.bounds];
    view.editable=NO;
    view.selectable=YES;
    view.drawsBackground=NO;
    view.horizontallyResizable=YES;
    view.verticallyResizable=YES;
    view.minSize=NSMakeSize(1,1);
    view.maxSize=NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    view.textContainer.widthTracksTextView=NO;
    view.textContainer.heightTracksTextView=NO;
    view.textContainer.containerSize=NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    view.textContainerInset=NSMakeSize(6,6);
    view.textContainer.lineFragmentPadding=0;
    view.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    scroll.documentView=view;
    return (__bridge_retained void *)scroll;
}
void wb_search_preview_background(void *ptr, uint32_t rgb) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    WBSearchPreview *view=scroll.documentView;
    NSColor *background=wbRGB(rgb);
    if (!scroll.drawsBackground || ![scroll.backgroundColor isEqual:background]) {
        scroll.drawsBackground=YES;
        scroll.backgroundColor=background;
        view.drawsBackground=YES;
        view.backgroundColor=background;
    }
}
typedef struct {const uint8_t *data;size_t size,number,start,length;} WBSearchLine;
void wb_search_lines(void *ptr,const WBSearchLine *lines,size_t count,size_t selected){
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    WBSearchPreview *view=scroll.documentView;
    NSMutableAttributedString *text=[NSMutableAttributedString new];
    NSFont *font=wbInterfaceFont ?: [NSFont systemFontOfSize:13];
    NSColor *fg=wbForeground ?: NSColor.textColor;
    NSColor *hint=wbHint ?: NSColor.secondaryLabelColor;
    NSMutableParagraphStyle *style=[NSMutableParagraphStyle new];
    style.paragraphSpacing=1;
    style.tabStops=@[[[NSTextTab alloc] initWithTextAlignment:NSTextAlignmentRight location:50 options:@{}],
                     [[NSTextTab alloc] initWithTextAlignment:NSTextAlignmentLeft location:60 options:@{}]];
    NSDictionary *attrs=@{NSForegroundColorAttributeName:fg,NSFontAttributeName:font,NSParagraphStyleAttributeName:style};
    view.hitRow=NSMakeRange(0,0);
    for(size_t i=0;i<count;i++){
        WBSearchLine item=lines[i];
        NSString *line=[[NSString alloc] initWithBytes:item.data length:item.size encoding:NSUTF8StringEncoding];
        NSString *number=[NSString stringWithFormat:@"\t%zu\t",item.number];
        NSUInteger pos=text.length;
        [text appendAttributedString:[[NSAttributedString alloc] initWithString:
            [NSString stringWithFormat:@"%@%@%@",number,line,i+1<count?@"\n":@""] attributes:attrs]];
        NSRange prefix=NSMakeRange(pos,number.length);
        [text addAttribute:NSFontAttributeName value:[NSFont monospacedDigitSystemFontOfSize:font.pointSize weight:NSFontWeightRegular] range:prefix];
        if(item.number!=selected){
            [text addAttribute:NSForegroundColorAttributeName value:hint range:prefix];
            continue;
        }
        view.hitRow=NSMakeRange(pos,number.length+line.length);
        if(item.length && item.start<=line.length && item.length<=line.length-item.start){
            NSRange span=NSMakeRange(pos+number.length+item.start,item.length);
            [text addAttribute:NSFontAttributeName value:[NSFontManager.sharedFontManager convertFont:font toHaveTrait:NSBoldFontMask] range:span];
            [text addAttribute:NSUnderlineStyleAttributeName value:@(NSUnderlineStyleSingle) range:span];
        }
    }
    [view.textStorage setAttributedString:text];
    [view setSelectedRange:NSMakeRange(0,0)];
    [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
    NSRect used=[view.layoutManager usedRectForTextContainer:view.textContainer];
    [view setFrameSize:NSMakeSize(MAX(scroll.contentSize.width,ceil(NSMaxX(used))+12),MAX(scroll.contentSize.height,ceil(NSMaxY(used))+12))];
    [view scrollPoint:NSZeroPoint];
    view.needsDisplay=YES;
}
#ifdef WB_FIXTURES
static BOOL wbDocumentCopy(NSEvent *key,NSWindow *window);

// NSTextView tracks drags inside mouseDown:. Use the application's own event
// queue, never the system mouse or another process's window.
static BOOL wbFixtureSearchDrag(WBSearchPreview *view, NSRange wanted, NSPasteboard *board) {
    if(!wanted.length || NSMaxRange(wanted)>=view.string.length)return NO;
    NSWindow *window=view.window;
    [view setSelectedRange:NSMakeRange(0,0)];
    if(![window makeFirstResponder:view] || window.firstResponder!=view){
        fprintf(stderr,"Search drag focus failed accepts=%d responder=%s hidden=%d\n",view.acceptsFirstResponder,
            window.firstResponder.className.UTF8String?:"none",view.hiddenOrHasHiddenAncestor);
        return NO;
    }
    NSPoint ends[2];
    for(int i=0;i<2;i++){
        NSUInteger index=i?NSMaxRange(wanted):wanted.location;
        NSRange glyphs=[view.layoutManager glyphRangeForCharacterRange:NSMakeRange(index,1) actualCharacterRange:NULL];
        NSRect rect=[view.layoutManager boundingRectForGlyphRange:glyphs inTextContainer:view.textContainer];
        NSPoint pt=NSMakePoint(view.textContainerOrigin.x+NSMinX(rect)+0.2,
                               view.textContainerOrigin.y+NSMidY(rect));
        NSUInteger insertion=[view characterIndexForInsertionAtPoint:pt];
        if(insertion!=index || !NSPointInRect(pt,view.visibleRect)){
            fprintf(stderr,"Search drag layout=%d requested=%tu got=%tu visible=%d\n",i,index,insertion,NSPointInRect(pt,view.visibleRect));
            return NO;
        }
        ends[i]=[view convertPoint:pt toView:nil];
    }
    NSTimeInterval now=NSProcessInfo.processInfo.systemUptime;
    NSEventType types[]={NSEventTypeLeftMouseDown,NSEventTypeLeftMouseDragged,NSEventTypeLeftMouseUp};
    for(int i=2;i>=0;--i) {
        NSEvent *e=[NSEvent mouseEventWithType:types[i] location:ends[i!=0] modifierFlags:0
                  timestamp:now-0.12+0.05*i windowNumber:window.windowNumber context:nil
                  eventNumber:20+i clickCount:1 pressure:i==2?0:1];
        if(i)[NSApp postEvent:e atStart:YES];else [view mouseDown:e];
    }
    fprintf(stderr,"Search drag start=%tu length=%tu expected=%tu,%tu\n",
        view.selectedRange.location,view.selectedRange.length,wanted.location,wanted.length);
    if(!NSEqualRanges(view.selectedRange,wanted) || window.firstResponder!=view)return NO;
    NSEvent *copy=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand timestamp:now windowNumber:window.windowNumber
        context:nil characters:@"c" charactersIgnoringModifiers:@"c" isARepeat:NO keyCode:8];
    view.fixtureBoard=board;
    BOOL routed=wbDocumentCopy(copy,window);
    view.fixtureBoard=nil;
    return routed && [[board stringForType:NSPasteboardTypeString] isEqual:[view.string substringWithRange:wanted]];
}
bool wb_fixture_search_selection(void *ptr){
    WBSearchPreview *view=[(__bridge NSScrollView *)ptr documentView];
    if(testing)fprintf(stderr,"Search selection attached=%d enabled=%d row=%tu text=%tu\n",view.window.sheetParent!=nil,view.selectable&&!view.editable,view.hitRow.length,view.string.length);
    if(!testing || !view.window.sheetParent || view.editable || !view.selectable || !view.hitRow.length)return false;
    NSRange range=[view.string rangeOfString:@"function hello" options:0 range:view.hitRow];
    fprintf(stderr,"Search range=%tu span=%tu underline=%d\n",range.location,range.length,range.location!=NSNotFound && [view.textStorage attribute:NSUnderlineStyleAttributeName atIndex:range.location effectiveRange:NULL]!=nil);
    if(range.location==NSNotFound || ![view.textStorage attribute:NSUnderlineStyleAttributeName atIndex:range.location effectiveRange:NULL])return false;
    NSRange marked;
    NSNumber *underline=[view.textStorage attribute:NSUnderlineStyleAttributeName atIndex:range.location effectiveRange:&marked];
    NSFont *font=[view.textStorage attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
    if(!NSEqualRanges(range,marked) || underline.integerValue!=NSUnderlineStyleSingle ||
       !([NSFontManager.sharedFontManager traitsOfFont:font]&NSBoldFontMask))return false;
    NSPasteboard *pb=[NSPasteboard pasteboardWithUniqueName];
    NSString *initial=view.string.copy;
    NSRange multi=[initial rangeOfString:@"// 😀\n\t2\texport function hello"];
    BOOL single=wbFixtureSearchDrag(view,range,pb) && [[pb stringForType:NSPasteboardTypeString] isEqual:@"function hello"];
    BOOL cross=single && multi.location!=NSNotFound && wbFixtureSearchDrag(view,multi,pb);
    BOOL ok=cross && [initial isEqual:view.string] && !view.editable && view.selectable;
    fprintf(stderr,"Search pointer=%d multiline=%d command_copy=%d highlight=1\n",single,cross,ok);
    [pb releaseGlobally];
    return ok;
}
#endif
