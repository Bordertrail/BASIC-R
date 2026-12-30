extern void wb_display_channels(double r,double g,double b,uint32_t background,double result[3]);
static NSColor *wbContrastColor(NSColor *source, uint32_t background){
    NSColor *rgb=[source colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!rgb)return source;
    double channels[3];
    wb_display_channels(rgb.redComponent,rgb.greenComponent,rgb.blueComponent,background,channels);
    return [NSColor colorWithSRGBRed:channels[0] green:channels[1] blue:channels[2] alpha:1];
}
static void wbWideTextView(WBSourceView *text,NSSize inset){
    NSScrollView *scroll=text.enclosingScrollView;
    scroll.rulersVisible=NO;
    scroll.hasHorizontalScroller=YES;
    scroll.autohidesScrollers=YES;
    scroll.drawsBackground=NO;
    text.drawsBackground=NO;
    text.horizontallyResizable=YES;
    text.textContainerInset=inset;
    text.maxSize=NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    text.textContainer.widthTracksTextView=NO;
    text.textContainer.containerSize=text.maxSize;
}
void wb_diff_style(void *ptr){
    WBSourceView *text=wb_source(ptr);
    text.diffStyle=YES;
    wbWideTextView(text,NSMakeSize(9,8));
    text.textContainer.lineFragmentPadding=0;
    // GPUI cuts an opening for each native view. A transparent scroll
    // view here would reveal the window's terminal fill, not the panel.
    // Use the same editor surface that follows theme and palette reloads.
    text.enclosingScrollView.drawsBackground=YES;
    text.enclosingScrollView.backgroundColor=text.backgroundColor;
}
void wb_comparison_style(void *ptr){
    wb_diff_style(ptr);
    WBSourceView *text=wb_source(ptr);
    text.textContainerInset=NSMakeSize(6,6);
    text.textContainer.lineFragmentPadding=0;
}
#ifdef WB_FIXTURES
bool wb_diff_probe(void *ptr){
    WBSourceView *text=wb_source(ptr);
    if(testing)fprintf(stderr,"Diff scroll=%s frame=%s clip=%s visible=%s window=%d\n",NSStringFromRect(text.enclosingScrollView.frame).UTF8String,NSStringFromRect(text.frame).UTF8String,NSStringFromRect(text.enclosingScrollView.contentView.bounds).UTF8String,NSStringFromRect(text.visibleRect).UTF8String,text.window!=nil);
    return testing && text.window && !text.editable && text.horizontallyResizable &&
        !text.textContainer.widthTracksTextView && !text.enclosingScrollView.rulersVisible &&
        text.enclosingScrollView.hasHorizontalScroller && text.textContainer.lineFragmentPadding==0 &&
        NSEqualSizes(text.textContainerInset,NSMakeSize(9,8));
}
#endif
// AppKit may ask for layout at scroll speed. Resolve each palette once,
// including alpha compositing before contrast correction for custom backgrounds.
static NSColor *wbSyntaxColors[7],*wbDiffColors[7];
static void wbResolveSyntax(NSColor *ink){
    ink=ink ?: wbForeground ?: wbRGB(0xe1e5ef);
    if([wbSyntaxInk isEqual:ink])return;
    wbSyntaxInk=ink;
    wbSyntaxColors[0]=[ink colorWithAlphaComponent:.66];
    wbDiffColors[0]=wbHint ?: wbRGB(0xa1aabb);
    for(int i=1;i<=6;i++){
        ghostty_config_color_s c=editorPalette.colors[i];
        uint32_t raw=(c.r<<16)|(c.g<<8)|c.b;
        NSColor *base=wbRGB(raw);
        wbSyntaxColors[i]=[base blendedColorWithFraction:.30 ofColor:ink] ?: base;
        if(i<=2)wbDiffColors[i]=wbDiffBackground<=0xffffff
            ? wbContrastColor(base,wbDiffBackground) : base;
    }
    if(wbDiffBackground<=0xffffff){
        for(int i=0;i<=6;i++){
            NSColor *opaque=wbSyntaxColors[i];
            if(opaque.alphaComponent<1){
                opaque=[wbBackground blendedColorWithFraction:opaque.alphaComponent
                    ofColor:[opaque colorWithAlphaComponent:1]] ?: ink;
            }
            wbSyntaxColors[i]=wbContrastColor(opaque,wbDiffBackground);
        }
    }
    for(int i=3;i<=6;i++)wbDiffColors[i]=wbSyntaxColors[i];
}

uint32_t wb_tree_modified_color(void) {
    wbResolveSyntax(wbForeground);
    return wbPackedColor(wbSyntaxColors[3]);
}

// Tree-sitter can emit nested captures. If either endpoint is out of
// order, preserve the original precedence and use the linear paint path.
static bool wbOrderedSpans(const size_t *ranges,size_t count){
    size_t priorStart=0,priorEnd=0;
    for(size_t i=0;i<count;i++){
        size_t start=ranges[3*i],len=ranges[3*i+1];
        if(start<priorStart || len>SIZE_MAX-start || start+len<priorEnd)return false;
        priorStart=start;
        priorEnd=start+len;
    }
    return true;
}
static NSRange wbVisibleRuns(const size_t *ranges,size_t count,NSRange visible,BOOL ordered){
    if(!visible.length)return NSMakeRange(0,0);
    if(!ordered)return NSMakeRange(0,count);
    size_t lo=0,hi=count;
    while(lo<hi){
        size_t mid=lo+(hi-lo)/2;
        if(ranges[3*mid]+ranges[3*mid+1]<=visible.location)lo=mid+1;
        else hi=mid;
    }
    size_t first=lo;
    hi=count;
    while(lo<hi){
        size_t mid=lo+(hi-lo)/2;
        if(ranges[3*mid]<NSMaxRange(visible))lo=mid+1;
        else hi=mid;
    }
    return NSMakeRange(first,lo-first);
}
#ifdef WB_FIXTURES
bool wb_fixture_visible_runs(const size_t *ranges,size_t count,size_t start,size_t length,size_t *result){
    bool ordered=wbOrderedSpans(ranges,count);
    NSRange clipped=wbVisibleRuns(ranges,count,NSMakeRange(start,length),ordered);
    result[0]=clipped.location;
    result[1]=clipped.length;
    return ordered;
}
// Test the attributes already painted by the editor, including the actual
// alpha for comments. Never call wb_visible_syntax from this observation.
bool wb_fixture_syntax_range(void *ptr,size_t start,size_t length,size_t role){
    WBSourceView *v=wb_source(ptr);
    if(!testing || !v.window || v.hiddenOrHasHiddenAncestor || !length ||
       start>=v.string.length || length>v.string.length-start || role>7)return false;
    if(role<7){
        if(start<v.painted.location || start+length>NSMaxRange(v.painted))return false;
        wbResolveSyntax(v.textColor);
    }
    for(NSUInteger offset=start;offset<start+length;){
        NSRange span=NSMakeRange(0,0);
        NSColor *c=[v.layoutManager temporaryAttribute:NSForegroundColorAttributeName
            atCharacterIndex:offset effectiveRange:&span];
        if(role<7 ? ![c isEqual:wbSyntaxColors[role]] : c!=nil)return false;
        if(span.location==NSNotFound || NSMaxRange(span)<=offset)return false;
        offset=NSMaxRange(span);
    }
    return true;
}
uint32_t wb_fixture_syntax_color(void *ptr,size_t role,bool diff){
    wbResolveSyntax(wb_source(ptr).textColor);
    if(role>6)return UINT32_MAX;
    NSColor *c=diff?wbDiffColors[role]:wbSyntaxColors[role];
    return c.alphaComponent==1 ? wbPackedColor(c) : UINT32_MAX;
}
#endif

// Temporary layout attributes never enter NSTextStorage or the undo stack.
void wb_highlight(void *ptr,const size_t *ranges,size_t count) {
    WBSourceView *text=wb_source(ptr);
    NSLayoutManager *layout=text.layoutManager;
    if(text.hasMarkedText || (!count && !text.syntaxSpans.length && !text.painted.length)) return;
    NSUInteger length=text.string.length;
    [layout removeTemporaryAttribute:NSForegroundColorAttributeName forCharacterRange:NSMakeRange(0,length)];
    text.painted=NSMakeRange(0,0);
    text.orderedSpans=wbOrderedSpans(ranges,count);
    text.syntaxSpans=count?[NSData dataWithBytes:ranges length:count*3*sizeof(size_t)]:nil;
    wb_visible_syntax(text);
}
static void wb_visible_syntax(WBSourceView *text){
    NSData *data=text.syntaxSpans;
    if(!data.length||text.hasMarkedText||!text.window)return;
    // A newly mounted or covered native child may still have an empty
    // visibleRect. Limit prepainting to the scroll view's own clip bounds.
    NSRect box=text.visibleRect;
    if(NSIsEmptyRect(box))box=text.enclosingScrollView.documentVisibleRect;
    if(NSIsEmptyRect(box))return;
    NSPoint origin=text.textContainerOrigin;
    box=NSOffsetRect(box,-origin.x,-origin.y);
    NSLayoutManager *layout=text.layoutManager;
    NSTextContainer *container=text.textContainer;
    [layout ensureLayoutForBoundingRect:box inTextContainer:container];
    NSRange glyphs=[layout glyphRangeForBoundingRectWithoutAdditionalLayout:box inTextContainer:container];
    if(!glyphs.length)return;
    NSRange visible=[layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL];
    if(!visible.length||NSEqualRanges(visible,text.painted))return;
    NSUInteger length=text.string.length;
    if(text.painted.length && NSMaxRange(text.painted)<=length)
        [layout removeTemporaryAttribute:NSForegroundColorAttributeName forCharacterRange:text.painted];
    text.painted=visible;
    const size_t *ranges=data.bytes;
    size_t count=data.length/(3*sizeof(size_t));
    wbResolveSyntax(text.textColor);
    NSRange runs=wbVisibleRuns(ranges,count,visible,text.orderedSpans);
    for(size_t i=runs.location;i<NSMaxRange(runs);i++){
        size_t start=ranges[3*i],len=ranges[3*i+1],role=ranges[3*i+2];
        if(role>6 || start>length || len>length-start) continue;
        NSRange paint=NSIntersectionRange(visible,NSMakeRange(start,len));
        if(paint.length)[layout addTemporaryAttribute:NSForegroundColorAttributeName value:(text.diffStyle?wbDiffColors[role]:wbSyntaxColors[role]) forCharacterRange:paint];
    }
}
bool wb_has_color(void *ptr,size_t at){
    WBSourceView *text=wb_source(ptr);
    if(testing)fprintf(stderr,"Viewport at=%zu mounted=%d spans=%zu range=%s rect=%s\n",at,text.window!=nil,text.syntaxSpans.length/(3*sizeof(size_t)),NSStringFromRange(text.painted).UTF8String,NSStringFromRect(text.visibleRect).UTF8String);
    return at<text.string.length && [text.layoutManager temporaryAttribute:NSForegroundColorAttributeName atCharacterIndex:at effectiveRange:NULL]!=nil;
}
void wb_reveal(void *ptr,size_t location,size_t length){
    NSTextView *text=wb_source(ptr);
    if(text.hasMarkedText || location>text.string.length || length>text.string.length-location)return;
    NSRange range=NSMakeRange(location,length);
    text.selectedRange=range;
    [text scrollRangeToVisible:range];
    [text showFindIndicatorForRange:range];
}
bool wb_replace_block(void *ptr,size_t location,const char *expected,const char *replacement){
    NSTextView *text=wb_source(ptr);
    NSString *before=[NSString stringWithUTF8String:expected];
    NSString *after=[NSString stringWithUTF8String:replacement];
    if(!text.isEditable || text.hasMarkedText || !before || !after ||
       location>text.string.length || before.length>text.string.length-location)return false;
    NSRange range=NSMakeRange(location,before.length);
    if(![[text.string substringWithRange:range] isEqualToString:before])return false;
    [text breakUndoCoalescing];
    [text insertText:after replacementRange:range];
    [text breakUndoCoalescing];
    return true;
}
