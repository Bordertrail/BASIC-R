// Included inside WBTerminal. Fetch only on demand, never log screen content.
- (BOOL)isAccessibilityElement {return YES;}
- (NSAccessibilityRole)accessibilityRole {return NSAccessibilityTextAreaRole;}
- (NSString *)accessibilityHelp {return @"Terminal content area";}
- (NSString *)accessibilityLabel {return self.locked?@"Read-only terminal":[super accessibilityLabel];}
- (NSString *)wbAccessibleText {
    if(!_surface || self.passwordInput)return @"";
    NSTimeInterval now=NSProcessInfo.processInfo.systemUptime;
    if(_axContent && now-_axCachedAt<0.5)return _axContent;
    ghostty_selection_s rect={
        .top_left={.tag=GHOSTTY_POINT_SCREEN,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=GHOSTTY_POINT_SCREEN,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}
    };
    ghostty_text_s text={0};
    if(!ghostty_surface_read_text(_surface,rect,&text))return @"";
    _axContent=[[NSString alloc]initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding] ?: @"";
    ghostty_surface_free_text(_surface,&text);
    _axCachedAt=now;
    return _axContent;
}
- (id)accessibilityValue {return self.wbAccessibleText;}
- (NSRange)accessibilitySelectedTextRange {return self.passwordInput?NSMakeRange(0,0):self.selectedRange;}
- (NSString *)accessibilitySelectedText {
    if(self.passwordInput)return nil;
    return [self attributedSubstringForProposedRange:NSMakeRange(0,1) actualRange:NULL].string;
}
// SurfaceView uses Swift String.count and prefix(_:) for these queries.
// Range-based queries still use NSRange offsets measured in UTF-16.
- (NSUInteger)wbCharacterCount:(NSString *)s prefix:(NSUInteger)limit end:(NSUInteger *)end {
    __block NSUInteger count=0, offset=0;
    if(limit) [s enumerateSubstringsInRange:NSMakeRange(0,s.length)
        options:NSStringEnumerationByComposedCharacterSequences|NSStringEnumerationSubstringNotRequired
        usingBlock:^(NSString *unit,NSRange range,NSRange whole,BOOL *stop) {
            offset=NSMaxRange(range);
            if(++count>=limit)*stop=YES;
        }];
    if(end)*end=offset;
    return count;
}
- (NSInteger)accessibilityNumberOfCharacters {
    return [self wbCharacterCount:self.wbAccessibleText prefix:NSUIntegerMax end:NULL];
}
- (NSRange)accessibilityVisibleCharacterRange {return NSMakeRange(0,self.accessibilityNumberOfCharacters);}
- (NSInteger)accessibilityLineForIndex:(NSInteger)index {
    if(index<0)return NSNotFound;
    NSString *s=self.wbAccessibleText;
    NSUInteger end=0;
    [self wbCharacterCount:s prefix:(NSUInteger)index end:&end];
    NSCharacterSet *breaks=NSCharacterSet.newlineCharacterSet;
    NSUInteger count=0;
    for(NSUInteger i=0;i<end;i++)if([breaks characterIsMember:[s characterAtIndex:i]])count++;
    return count;
}
- (NSString *)accessibilityStringForRange:(NSRange)r {
    NSString *s=self.wbAccessibleText;
    if(r.location>s.length || r.length>s.length-r.location)return nil;
    for(NSUInteger i=0;i<2;i++){
        NSUInteger n=i?NSMaxRange(r):r.location;
        if(n<s.length && [s rangeOfComposedCharacterSequenceAtIndex:n].location!=n)return nil;
    }
    return [s substringWithRange:r];
}
- (NSAttributedString *)accessibilityAttributedStringForRange:(NSRange)r {
    if(!_surface)return nil;
    NSString *s=[self accessibilityStringForRange:r];
    if(!s)return nil;
    id font=CFBridgingRelease(ghostty_surface_quicklook_font(_surface));
    return [[NSAttributedString alloc]initWithString:s attributes:font?@{NSFontAttributeName:font}:nil];
}
- (void)wbSelectionChanged {
    NSUInteger generation=++_axSelection;
    __weak WBTerminal *weak=self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,100*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        WBTerminal *v=weak;
        if(v.surface && generation==v.axSelection && !v.passwordInput)
            NSAccessibilityPostNotification(v,NSAccessibilitySelectedTextChangedNotification);
    });
}
- (NSArray *)accessibilityChildren {
    NSArray *children=[super accessibilityChildren] ?: @[];
    if(!_surface || !self.window)return children;
    uint16_t status=wb_ax_progress((__bridge void *)self);
    uint8_t state=status>>8;
    int8_t percent=(int8_t)(status&255);
    if(!state){_axProgress=nil;return children;}
    NSString *label=@"Terminal progress",*value=@"Indeterminate progress";
    switch(state){
        case 2: label=@"Terminal progress - Error";value=@"Operation failed";break;
        case 3: label=@"Terminal progress - In progress";value=@"Operation in progress";break;
        case 4: label=@"Terminal progress - Paused";value=@"Operation paused at completion";break;
    }
    if(percent>=0)value=[NSString stringWithFormat:@"%d percent complete",percent];
    if(!_axProgress)_axProgress=[NSAccessibilityElement accessibilityElementWithRole:NSAccessibilityProgressIndicatorRole frame:NSZeroRect label:label parent:self];
    _axProgress.accessibilityLabel=label;
    _axProgress.accessibilityValue=value;
    NSRect frame=[self.window convertRectToScreen:[self convertRect:self.bounds toView:nil]];
    frame.origin.y=NSMaxY(frame)-2;
    frame.size.height=2;
    _axProgress.accessibilityFrame=frame;
    return [children arrayByAddingObject:_axProgress];
}
#ifdef WB_FIXTURES
- (BOOL)wbCheckAccessible:(uint32_t)stage {
    if(!testing || !_surface)return NO;
    if(stage==68){
        NSString *screen=self.accessibilityValue;
        NSRange range=[screen rangeOfString:@"双击Shift"];
        BOOL value=range.location!=NSNotFound && [self.accessibilityRole isEqual:NSAccessibilityTextAreaRole] &&
            [[self accessibilityStringForRange:range] isEqual:@"双击Shift"] &&
            [[[self accessibilityAttributedStringForRange:range] string] isEqual:@"双击Shift"] &&
            ![self accessibilityStringForRange:NSMakeRange(NSNotFound,4)] &&
            [self.accessibilitySelectedText containsString:@"双击Shift"];
        NSRange emoji=[screen rangeOfString:@"😀"],accent=[screen rangeOfString:@"e\u0301" options:NSLiteralSearch];
        NSRange flag=[screen rangeOfString:@"🇨🇳" options:NSLiteralSearch];
        BOOL clusters=emoji.location!=NSNotFound && accent.length==2 && flag.length==4 &&
            ![self accessibilityStringForRange:NSMakeRange(emoji.location,1)] &&
            ![self accessibilityStringForRange:NSMakeRange(accent.location,1)] &&
            ![self accessibilityStringForRange:NSMakeRange(flag.location,2)] &&
            [[self accessibilityStringForRange:flag] isEqual:@"🇨🇳"] &&
            (NSUInteger)self.accessibilityNumberOfCharacters<=screen.length-5 &&
            self.accessibilityVisibleCharacterRange.length==(NSUInteger)self.accessibilityNumberOfCharacters &&
            [self accessibilityLineForIndex:0]==0 &&
            [self accessibilityLineForIndex:self.accessibilityNumberOfCharacters]==(NSInteger)[screen componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet].count-1;
        fprintf(stderr,"AX Chinese selection=%d graphemes=%d\n",value,clusters);
        value &= clusters;
        return value;
    }
    NSString *expected=stage==0?@"37 percent complete":stage==1?@"Operation in progress":@"100 percent complete";
    for(id child in self.accessibilityChildren){
        if([[child accessibilityRole] isEqual:NSAccessibilityProgressIndicatorRole])
            return [[child accessibilityValue] isEqual:expected];
    }
    return NO;
}
#endif
