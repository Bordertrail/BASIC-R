// Own the editor hierarchy for the entire native view lifetime. AppKit's
// shared field editor can detach while GPUI is still reconciling focus.
@class WBInput;
@interface WBInputText : NSTextView
@property(nonatomic,readonly) BOOL gpuiAccessibilityFocusRequested;
@property(nonatomic) BOOL wrappingTextField;
@property(copy) NSAttributedString *hint;
@property(strong) NSUndoManager *inputUndo;
@property(weak) WBInput *pendingStyle;
@end
@interface WBInput : NSScrollView <NSTextViewDelegate>
@property(nonatomic,strong) WBInputText *input;
@property(nonatomic,strong,readonly) NSFont *fieldFace;
@property(nonatomic) BOOL usesSingleLineMode, searchPattern, commandPalette, treeFilter, hexColor, launcherCommand;
@property(nonatomic,weak) WBSourceView *fontSource;
@property(nonatomic,copy) NSString *stringValue;
@property(nonatomic,copy) NSAttributedString *placeholderAttributedString;
- (void)applyFont;
- (void)applyUnmarkedStyle;
@end
@implementation WBInputText
#include "accessibility_focus.inc"
- (NSAccessibilityRole)accessibilityRole {
    return self.wrappingTextField || self.textContainer.maximumNumberOfLines==1
        ? NSAccessibilityTextFieldRole : [super accessibilityRole];
}
- (BOOL)resignFirstResponder {
    BOOL ok=[super resignFirstResponder];
    // Separate command editors share the behavior of native text fields.
    // Do not leave an inactive selection on the previously focused URL.
    if(ok && [self.delegate isKindOfClass:WBInput.class] && ((WBInput *)self.delegate).launcherCommand
        && !self.hasMarkedText && self.selectedRange.length && NSMaxRange(self.selectedRange)<=self.string.length)
        self.selectedRange=NSMakeRange(NSMaxRange(self.selectedRange),0);
    return ok;
}
- (void)finishPendingStyle {
    if(self.hasMarkedText)return;
    WBInput *owner=_pendingStyle;
    _pendingStyle=nil;
    [owner applyFont];
}
- (void)unmarkText {
    [super unmarkText];
    [self finishPendingStyle];
}
- (void)insertText:(id)value replacementRange:(NSRange)range {
    [super insertText:value replacementRange:range];
    [self finishPendingStyle];
}
- (void)setMarkedText:(id)value selectedRange:(NSRange)selection replacementRange:(NSRange)range {
    [super setMarkedText:value selectedRange:selection replacementRange:range];
    [self finishPendingStyle];
}
- (NSUndoManager *)undoManager {
    if(!_inputUndo)_inputUndo=[NSUndoManager new];
    return _inputUndo;
}
- (void)drawRect:(NSRect)rect {
    [super drawRect:rect];
    if(!self.string.length && self.hint.length){
        [self.hint drawAtPoint:NSMakePoint(self.textContainer.lineFragmentPadding,self.textContainerInset.height)];
    }
}
@end
static NSHashTable<WBInput *> *wbFields;
@implementation WBInput
- (instancetype)initWithFrame:(NSRect)frame {
    if(!(self=[super initWithFrame:frame]))return nil;
    if(!wbFields)wbFields=[NSHashTable weakObjectsHashTable];
    [wbFields addObject:self];
    _input=[[WBInputText alloc] initWithFrame:self.contentView.bounds];
    _input.richText=NO;
    _input.allowsUndo=YES;
    _input.automaticQuoteSubstitutionEnabled=NO;
    _input.automaticDashSubstitutionEnabled=NO;
    _input.automaticTextReplacementEnabled=NO;
    _input.automaticSpellingCorrectionEnabled=NO;
    _input.automaticTextCompletionEnabled=NO;
    _input.minSize=NSMakeSize(0,20);
    _input.maxSize=NSMakeSize(1000000,1000000);
    _input.textContainerInset=NSMakeSize(0,3);
    _input.delegate=self;
    self.documentView=_input;
    self.usesSingleLineMode=YES;
    [self applyFont];
    return self;
}
- (void)applyFont{
    // Keep the IME's attributed range intact. Resolve the latest style
    // only once text input has finished, even if several reloads arrived.
    if(_input.hasMarkedText){_input.pendingStyle=self;return;}
    _input.pendingStyle=nil;
    [self applyUnmarkedStyle];
}
- (void)applyUnmarkedStyle{
    if(self.commandPalette)_fieldFace=wbPaletteFont ?: [NSFont systemFontOfSize:20 weight:NSFontWeightLight];
    else if(self.hexColor || self.launcherCommand)_fieldFace=wbInterfaceFont ?: [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    else if(self.treeFilter)_fieldFace=wbTreeFont ?: wbInterfaceFont ?: [NSFont systemFontOfSize:13];
    else _fieldFace=self.searchPattern ? (self.fontSource.documentFace ?: wbEditorFont ?: [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular]) : (wbInterfaceFont ?: [NSFont systemFontOfSize:13]);
    // NSTextView.font reports the first run, which may be the CJK or
    // emoji fallback. Size the hint and the field from the configured face.
    _input.font=_fieldFace;
    self.backgroundColor=_input.backgroundColor=wbBackground ?: wbRGB(0x181b21);
    if(self.treeFilter)_input.textContainerInset=NSMakeSize(0,1);
    _input.insertionPointColor=_input.textColor=wbForeground ?: wbRGB(0xe1e5ef);
    if(self.launcherCommand){
        self.backgroundColor=_input.backgroundColor=wbLight ? NSColor.whiteColor : wbRGB(0x373634);
        _input.textColor=_input.insertionPointColor=NSColor.labelColor;
        _input.textContainer.lineFragmentPadding=3;
        _input.textContainerInset=NSMakeSize(0,2);
    }
    self.placeholderAttributedString=_input.hint;
}
- (void)setUsesSingleLineMode:(BOOL)single{
    _usesSingleLineMode=single;
    _input.verticallyResizable=!single;
    _input.horizontallyResizable=single;
    _input.autoresizingMask=single?NSViewHeightSizable:NSViewWidthSizable;
    _input.textContainer.widthTracksTextView=!single;
    _input.textContainer.containerSize=NSMakeSize(single?1000000:self.contentSize.width,1000000);
    _input.textContainer.maximumNumberOfLines=single?1:0;
}
- (BOOL)acceptsFirstResponder{return YES;}
- (BOOL)becomeFirstResponder{return [self.window makeFirstResponder:_input];}
- (NSString *)stringValue{return _input.string;}
- (void)setStringValue:(NSString *)value{
    [_input.undoManager removeAllActions];
    _input.string=value ?: @"";
    [_input setSelectedRange:NSMakeRange(_input.string.length,0)];
    [_input scrollRangeToVisible:_input.selectedRange];
}
- (NSAttributedString *)placeholderAttributedString{return _input.hint;}
- (void)setPlaceholderAttributedString:(NSAttributedString *)value{
    if(!value)return;
    if(self.launcherCommand)_input.accessibilityPlaceholderValue=value.string;
    _input.hint=[[NSAttributedString alloc] initWithString:value.string attributes:@{
        NSForegroundColorAttributeName:self.launcherCommand ? NSColor.placeholderTextColor : self.searchPattern ? [_input.textColor colorWithAlphaComponent:0.66] : (wbHint ?: wbRGB(0xa1aabb)), NSFontAttributeName:_fieldFace}];
    _input.needsDisplay=YES;
}
- (BOOL)textView:(NSTextView *)view shouldChangeTextInRange:(NSRange)r replacementString:(NSString *)s{
    return !self.usesSingleLineMode||!s||[s rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location==NSNotFound;
}
@end
static void wbRefreshInputStyles(void){
    for(WBInput *field in wbFields)[field applyFont];
}
