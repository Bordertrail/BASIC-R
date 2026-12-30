// TextKit lays out glyph fragments, but the ruler numbers only logical lines.
@interface WBLineRuler : NSRulerView
@property(strong) NSMutableData *offsets;
@property(nonatomic) NSUInteger indexedLength;
@property(nonatomic) BOOL loading, thicknessDirty;
- (void)observeStorage:(NSTextStorage *)storage;
- (void)finishEdit;
@property(nonatomic) NSUInteger caretLocation,caretIndex;
@property(strong) NSFont *documentFace;
- (NSDictionary *)style;
- (void)rebuild;
- (void)updateThickness;
- (NSUInteger)indexAt:(NSUInteger)position;
- (void)readCaret:(size_t *)values at:(NSUInteger)location;
@end
@implementation WBLineRuler
- (void)rebuild {
    NSTextView *editor=(NSTextView *)self.clientView;
    NSString *text=editor.string;
    NSUInteger end=0,content=0;
    NSMutableData *data=[NSMutableData dataWithBytes:&end length:sizeof(end)];
    while(end<text.length) {
        [text getLineStart:NULL end:&end contentsEnd:&content forRange:NSMakeRange(end,0)];
        if(content<end) [data appendBytes:&end length:sizeof(end)];
    }
    self.offsets=data;
    _indexedLength=text.length;
    _caretLocation=NSNotFound;
    [self updateThickness];
}
- (void)observeStorage:(NSTextStorage *)storage {
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(edited:)
        name:NSTextStorageDidProcessEditingNotification object:storage];
}
- (void)edited:(NSNotification *)note {
    NSTextStorage *storage=note.object;
    if(_loading || !(storage.editedMask & NSTextStorageEditedCharacters))return;
    NSRange edit=storage.editedRange;
    NSInteger delta=storage.changeInLength;
    NSString *text=storage.string;
    NSUInteger count=_offsets.length/sizeof(NSUInteger);
    if(!count || edit.location==NSNotFound || (NSInteger)text.length-delta!=(NSInteger)_indexedLength ||
       (NSInteger)edit.length<delta || NSMaxRange(edit)>text.length) {
        _indexedLength=NSNotFound;
        return;
    }
    // Include both neighbors. Inserting/deleting at either end of a CRLF
    // can join two lines or split one even outside editedRange.
    NSUInteger first=[self indexAt:edit.location];
    if(first)first--;
    NSUInteger last=MIN(count,[self indexAt:NSMaxRange(edit)-delta]+2);
    const NSUInteger *old=_offsets.bytes;
    NSUInteger end=old[first],content=0;
    NSUInteger limit=last<count ? old[last]+delta : text.length;
    NSMutableData *middle=[NSMutableData data];
    while(end<limit) {
        [text getLineStart:NULL end:&end contentsEnd:&content forRange:NSMakeRange(end,0)];
        if(content<end && (last==count || end<limit)) [middle appendBytes:&end length:sizeof(end)];
    }
    if(end!=limit || (last<count && end!=0 && content==end)){
        _indexedLength=NSNotFound;
        return;
    }
    NSRange replaced=NSMakeRange((first+1)*sizeof(end),(last-first-1)*sizeof(end));
    [_offsets replaceBytesInRange:replaced withBytes:middle.bytes length:middle.length];
    if(delta!=0 && last<count){
        NSUInteger *starts=_offsets.mutableBytes;
        NSUInteger n=_offsets.length/sizeof(end);
        for(NSUInteger i=n-(count-last);i<n;i++)starts[i]+=delta;
    }
    _indexedLength=text.length;
    _caretLocation=NSNotFound;
    if(replaced.length!=middle.length)_thicknessDirty=YES;
}
- (void)finishEdit {
    if(_indexedLength!=((NSTextView *)self.clientView).string.length) [self rebuild];
    else if(_thicknessDirty) [self updateThickness];
    else self.needsDisplay=YES;
}
- (void)updateThickness {
    _thicknessDirty=NO;
    NSUInteger count=self.offsets.length/sizeof(NSUInteger);
    NSUInteger width=MAX(2,([NSString stringWithFormat:@"%lu",(unsigned long)count].length));
    NSString *digits=[@"" stringByPaddingToLength:width withString:@"0" startingAtIndex:0];
    self.ruleThickness=16+ceil([digits sizeWithAttributes:self.style].width);
    self.needsDisplay=YES;
}
- (NSDictionary *)style {
    NSTextView *editor=(NSTextView *)self.clientView;
    NSFont *base=self.documentFace ?: editor.font;
    NSFont *font=[NSFont fontWithDescriptor:base.fontDescriptor size:MAX(8,base.pointSize-1)];
    return @{NSFontAttributeName:font ?: base, NSForegroundColorAttributeName:[(editor.textColor ?: NSColor.textColor) colorWithAlphaComponent:.72]};
}
- (NSUInteger)indexAt:(NSUInteger)position {
    NSUInteger left=0,right=self.offsets.length/sizeof(NSUInteger);
    const NSUInteger *starts=self.offsets.bytes;
    while(left<right){
        NSUInteger mid=left+(right-left)/2;
        if(starts[mid]<=position) left=mid+1;
        else right=mid;
    }
    return left ? left-1 : 0;
}
- (void)readCaret:(size_t *)values at:(NSUInteger)location {
    if(!_offsets.length)return;
    // Rebuilding the logical line table invalidates this lookup even when
    // the insertion point has the same UTF-16 offset in the new document.
    if(_caretLocation!=location){
        _caretIndex=[self indexAt:location];
        _caretLocation=location;
    }
    values[0]=_caretIndex+1;
    values[1]=location-((const NSUInteger *)_offsets.bytes)[_caretIndex]+1;
}
- (void)drawRect:(NSRect)rect {
    NSTextView *editor=(NSTextView *)self.clientView;
    if(!editor || !self.offsets.length) return;
    [editor.backgroundColor setFill];
    NSRectClip(self.bounds);
    NSRectFill(NSIntersectionRect(rect,self.bounds));
    NSPoint origin=editor.textContainerOrigin;
    NSLayoutManager *layout=editor.layoutManager;
    NSTextContainer *container=editor.textContainer;
    NSRange visible=[layout glyphRangeForBoundingRect:NSOffsetRect(editor.visibleRect,-origin.x,-origin.y) inTextContainer:container];
    NSDictionary *style=self.style;
    void (^number)(NSUInteger,CGFloat)=^(NSUInteger location,CGFloat y){
        NSUInteger index=[self indexAt:location];
        if(((const NSUInteger *)self.offsets.bytes)[index]!=location) return;
        NSString *label=[NSString stringWithFormat:@"%lu",(unsigned long)index+1];
        NSSize size=[label sizeWithAttributes:style];
        NSPoint point=[self convertPoint:NSMakePoint(0,y+origin.y) fromView:editor];
        point.x=NSMaxX(self.bounds)-size.width-8;
        if(!self.flipped) point.y-=size.height;
        [label drawAtPoint:point withAttributes:style];
    };
    [layout enumerateLineFragmentsForGlyphRange:visible usingBlock:^(NSRect line,NSRect used,NSTextContainer *text,NSRange range,BOOL *stop){
        number([layout characterIndexForGlyphAtIndex:range.location],NSMinY(used));
    }];
    if(layout.extraLineFragmentTextContainer==container)
        number(editor.string.length,NSMinY(layout.extraLineFragmentUsedRect));
    [[editor.textColor colorWithAlphaComponent:.22] setFill];
    NSRectFill(NSMakeRect(NSMaxX(self.bounds)-1,NSMinY(self.bounds),1,NSHeight(self.bounds)));
}
@end
void wb_caret(void *ptr,size_t *values) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    WBLineRuler *ruler=(WBLineRuler *)scroll.verticalRulerView;
    NSTextView *text=scroll.documentView;
    NSUInteger location=text.selectedRange.location;
    [ruler readCaret:values at:MIN(location,text.textStorage.length)];
}
