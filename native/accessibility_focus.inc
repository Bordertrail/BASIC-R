// AppKit can request focus through NSAccessibility even with VoiceOver off.
// Limit the request to this visible control and this synchronous responder
// change. GPUI still owns focus reconciliation and checks the placement.
- (void)setAccessibilityFocused:(BOOL)focused {
    if(!focused){
        [super setAccessibilityFocused:NO];
        return;
    }
    [self wbRequestInputFocus];
}
// Tab traversal uses the same GPUI responder handshake as AX navigation.
- (void)wbRequestInputFocus {
    NSWindow *window=self.window;
    if(!window.isKeyWindow || self.hiddenOrHasHiddenAncestor || NSIsEmptyRect(self.visibleRect))return;
    if(window.firstResponder==self || _gpuiAccessibilityFocusRequested)return;
    _gpuiAccessibilityFocusRequested=YES;
    @try {
        [window makeFirstResponder:self];
    } @finally {
        _gpuiAccessibilityFocusRequested=NO;
    }
}
