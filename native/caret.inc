// ProjectTextEditor paints only the laid-out visual fragment at the insertion
// point. Read-only diffs, task logs and other NSTextViews keep their own styling.
@interface WBLineTextView : NSTextView
@property(nonatomic) BOOL showsCaretBand;
@property(nonatomic) NSRect previousCaretBand;
- (void)enableCaretBand;
- (NSRect)caretBand;
@end

@implementation WBLineTextView
- (void)enableCaretBand {
    if (self.showsCaretBand) return;
    self.showsCaretBand=YES;
    self.drawsBackground=NO; // The enclosing scroll view paints the editor theme.
    self.importsGraphics=NO;
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(wbSelectionChanged:)
        name:NSTextViewDidChangeSelectionNotification object:self];
    self.needsDisplay=YES;
}
- (NSRect)caretBand {
    if (!self.showsCaretBand) return NSZeroRect;
    NSRange selection=self.selectedRange;
    if (selection.length || selection.location>=self.textStorage.length) return NSZeroRect;
    NSLayoutManager *layout=self.layoutManager;
    if (!layout || selection.location>=layout.firstUnlaidCharacterIndex) return NSZeroRect;
    NSUInteger glyph=[layout glyphIndexForCharacterAtIndex:selection.location];
    NSRect line=[layout lineFragmentRectForGlyphAtIndex:glyph effectiveRange:NULL withoutAdditionalLayout:YES];
    return NSMakeRect(0,NSMinY(line)+self.textContainerOrigin.y,NSWidth(self.bounds),NSHeight(line));
}
- (void)wbSelectionChanged:(NSNotification *)note {
    NSRect band=self.caretBand;
    if (NSEqualRects(band,_previousCaretBand)) return;
    [self setNeedsDisplayInRect:_previousCaretBand];
    [self setNeedsDisplayInRect:band];
    _previousCaretBand=band;
}
- (void)drawRect:(NSRect)dirty {
    NSRect band=self.caretBand;
    if (NSIntersectsRect(band,dirty)) {
        NSColor *blue=[NSColor colorWithSRGBRed:145./255 green:186./255 blue:1 alpha:1];
        [[blue colorWithAlphaComponent:.13] setFill];
        NSRectFillUsingOperation(band,NSCompositingOperationSourceOver);
        [blue setFill];
        NSRectFill(NSMakeRect(0,NSMinY(band),2,NSHeight(band)));
        _previousCaretBand=band;
    }
    [super drawRect:dirty];
}
@end
