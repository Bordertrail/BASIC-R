// Opt-in diagnostics. These events are handed only to the test NSView.
// No global keyboard posting or access to the user's shell.
static NSString *const pinyinID=@"com.apple.inputmethod.SCIM.ITABC";
static void restoreInput(WBTerminal *v) {
    if(!v.previousInput) return;
    [v.inputContext discardMarkedText];
    [v unmarkText];
    if([v.inputContext.selectedKeyboardInputSource isEqual:pinyinID])
        v.inputContext.selectedKeyboardInputSource=v.previousInput;
    fprintf(stderr,"IME restored=%d\n",[v.inputContext.selectedKeyboardInputSource isEqual:v.previousInput]);
    v.imeBaseline=nil;
    v.previousInput=nil;
}
static BOOL wbLocalIMEKey(NSView *view, unsigned short code) {
    for(int up=0;up<2;up++){
        CGEventRef raw=CGEventCreateKeyboardEvent(NULL,code,!up);
        if(!raw)return NO;
        BOOL function=code==kVK_PageUp || code==kVK_PageDown || code==kVK_LeftArrow || code==kVK_RightArrow;
        CGEventSetFlags(raw,function?kCGEventFlagMaskSecondaryFn:0);
        NSEvent *key=[NSEvent eventWithCGEvent:raw];
        CFRelease(raw);
        if(!key || !NSApp.active || !view.window.keyWindow ||
           view.window.firstResponder!=view || view.hiddenOrHasHiddenAncestor)return NO;
        [view.window sendEvent:key];
    }
    return YES;
}

// Run only in the dedicated temporary editor project. Store the previous
// input source on its terminal too, so normal teardown also covers failure.
int wb_fixture_source_pinyin(void *ptr, void *terminal, unsigned step){
    WBSourceView *editor=wb_source(ptr);
    WBTerminal *owner=(__bridge WBTerminal *)terminal;
    const char *scenario=getenv("WB_CATALOG_TEST");
    if(!testing || !scenario || strcmp(scenario,"source-pinyin") || !NSApp.active ||
       !editor.window.keyWindow || editor.window!=owner.window || !editor.editable ||
       editor.window.firstResponder!=editor || editor.window.attachedSheet || NSApp.modalWindow)return -1;
    NSTextInputContext *ctx=editor.inputContext;
    if(step==0){
        if(editor.hasMarkedText || owner.previousInput || !ctx.selectedKeyboardInputSource ||
           ![ctx.keyboardInputSources containsObject:pinyinID])return -1;
        NSScrollView *scroll=editor.enclosingScrollView;
        [editor setSelectedRange:NSMakeRange(0,0)];
        BOOL visible=!NSIsEmptyRect(editor.caretBand) && !editor.drawsBackground;
        [editor setSelectedRange:NSMakeRange(0,1)];
        BOOL hidden=NSIsEmptyRect(editor.caretBand);
        [editor setSelectedRange:NSMakeRange(editor.string.length,0)];
        BOOL clipped=scroll.autohidesScrollers && scroll.clipsToBounds && scroll.hasVerticalScroller;
        fprintf(stderr,"Source IME caret=%d selection=%d eof=%d scroll=%d\n",
                visible,hidden,NSIsEmptyRect(editor.caretBand),clipped);
        if(!visible || !hidden || !NSIsEmptyRect(editor.caretBand) || !clipped)return -1;
        owner.previousInput=ctx.selectedKeyboardInputSource;
        ctx.selectedKeyboardInputSource=pinyinID;
        return 0;
    }
    if(!owner.previousInput)return -1;
    if(step<4)return 0;
    if(step==20){
        BOOL restored=[ctx.selectedKeyboardInputSource isEqual:owner.previousInput] &&
            [wbInputSourceID() isEqual:owner.previousInput];
        fprintf(stderr,"Source IME restored=%d\n",restored);
        if(restored)owner.previousInput=nil;
        return restored?1:-1;
    }
    if(![ctx.selectedKeyboardInputSource isEqual:pinyinID] || ![wbInputSourceID() isEqual:pinyinID])return -1;
    if(step==19){
        if(editor.hasMarkedText)return -1;
        ctx.selectedKeyboardInputSource=owner.previousInput;
        return 0;
    }
    static const unsigned short keys[]={kVK_ANSI_N,kVK_ANSI_I,kVK_ANSI_Equal,kVK_ANSI_Minus,
        kVK_Escape,kVK_ANSI_Z,kVK_ANSI_H,kVK_ANSI_O,kVK_ANSI_N,kVK_ANSI_G,
        kVK_ANSI_W,kVK_ANSI_E,kVK_ANSI_N,kVK_Space};
    if(step==18)return editor.hasMarkedText?-1:0;
    if(editor.hasMarkedText!=(step!=4 && step!=9))return -1;
    return wbLocalIMEKey(editor,keys[step-4])?0:-1;
}

// Exercise the same surface binding on either side of a real marked-text
// session. No key is posted to another window or to the global event queue.
int wb_fixture_pinyin_table(void *ptr, unsigned step){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !getenv("WB_PINYIN_TABLE") || !v.surface || !NSApp.active ||
       !v.window.keyWindow || v.testCommit)return -1;
    if(step==22){
        NSText *editor=v.imePeer.currentEditor;
        if(!editor || editor.string.length || !v.hasMarkedText ||
           editor.inputContext!=NSTextInputContext.currentInputContext)return -1;
        return wbLocalIMEKey(editor,kVK_ANSI_5)?0:-1;
    }
    if(step==23){
        // Verify each responder's input separately before returning focus.
        NSTextField *other=v.imePeer;
        BOOL moved=other.currentEditor && other.currentEditor==v.window.firstResponder;
        BOOL isolated=[other.currentEditor.string isEqual:@"5"];
        BOOL preserved=v.hasMarkedText && [screenText(v) hasSuffix:@"8"];
        BOOL returned=[v.window makeFirstResponder:v] && v.window.firstResponder==v;
        [other removeFromSuperview];
        fprintf(stderr,"Pinyin handoff moved=%d isolated=%d preserved=%d returned=%d\n",
                moved,isolated,preserved,returned);
        return moved && isolated && preserved && returned?0:-1;
    }
    if(!wb_ready(ptr))return -1;
    NSTextInputContext *ctx=v.inputContext;
    if(!step){
        if(!ctx.selectedKeyboardInputSource || ![ctx.keyboardInputSources containsObject:pinyinID] ||
           v.previousInput || v.hasMarkedText || wb_terminal_key_context(ptr))return -1;
        v.previousInput=ctx.selectedKeyboardInputSource;
        ctx.selectedKeyboardInputSource=pinyinID;
        return 0;
    }
    if(step<10)return 0;
    if(![ctx.selectedKeyboardInputSource isEqual:pinyinID] || ![wbInputSourceID() isEqual:pinyinID])return -1;
    if(step==10)return wbLocalIMEKey(v,kVK_ANSI_N)?0:-1;
    if(step==11)return v.hasMarkedText && wbLocalIMEKey(v,kVK_ANSI_I)?0:-1;
    if(step==12 || step==14){
        NSEvent *(^option)(NSEventType)=^NSEvent *(NSEventType type){
            return [NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:NSEventModifierFlagOption
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                characters:@"∆" charactersIgnoringModifiers:@"j" isARepeat:NO keyCode:kVK_ANSI_J];
        };
        if(step==12){
            NSString *before=[v.marked copy];
            BOOL stayed=before.length && ![v performKeyEquivalent:option(NSEventTypeKeyDown)]
                && [before isEqual:v.marked] && !wb_terminal_key_context(ptr);
            fprintf(stderr,"Pinyin table marked_preserved=%d\n",stayed);
            return stayed?0:-1;
        }
        if(v.hasMarkedText || wb_terminal_key_context(ptr))return -1;
        BOOL bound=[v performKeyEquivalent:option(NSEventTypeKeyDown)];
        if(bound)[v keyUp:option(NSEventTypeKeyUp)];
        BOOL cleared=bound && wb_terminal_key_context(ptr) && wb_fixture_active_find(ptr)
            && !wb_terminal_key_context(ptr) && wb_ready(ptr) && !v.hasMarkedText;
        fprintf(stderr,"Pinyin table bound=%d cleared_by_find=%d\n",bound,cleared);
        return cleared?0:-1;
    }
    if(step==13)return v.hasMarkedText && wbLocalIMEKey(v,kVK_Escape)?0:-1;
    // A programmatic change of first responder in this window can keep
    // the preedit alive. Check that it stays with the originating client
    // and that Escape cancels it without typing it into either client.
    const unsigned short sequence[]={kVK_ANSI_8,kVK_ANSI_S,kVK_ANSI_H,kVK_ANSI_I,
                                     kVK_PageDown,kVK_PageDown};
    if(step>=15 && step<=20){
        if(step==15){
            static const char activate[]="activate_key_table:desk";
            if(!ghostty_surface_binding_action(v.surface,activate,sizeof(activate)-1) ||
               !wb_terminal_key_context(ptr))return -1;
        }
        if(step>=17 && !v.hasMarkedText)return -1;
        return wbLocalIMEKey(v,sequence[step-15])?0:-1;
    }
    if(step==21){
        if(!v.hasMarkedText || ctx!=NSTextInputContext.currentInputContext)return -1;
        // The desk binding deactivates the table. The workspace Find action
        // must not steal the two-page composition or deliver it to the PTY.
        NSString *before=[v.marked copy];
        BOOL kept=wb_terminal_key_context(ptr) && wb_fixture_active_find(ptr) &&
            !wb_terminal_key_context(ptr) && [before isEqual:v.marked] &&
            v.window.firstResponder==v && ctx==NSTextInputContext.currentInputContext &&
            [screenText(v) hasSuffix:@"8"];
        fprintf(stderr,"Pinyin table marked_command=%d\n",kept);
        if(!kept)return -1;
        NSWindow *window=v.window;
        NSTextField *other=[[NSTextField alloc] initWithFrame:NSMakeRect(5,5,120,22)];
        v.imePeer=other;
        [window.contentView addSubview:other];
        if(![window makeFirstResponder:other])return -1;
        [window update];
        return 0;
    }
    if(step==24){
        if(!v.hasMarkedText || ctx!=NSTextInputContext.currentInputContext)return -1;
        return wbLocalIMEKey(v,kVK_Escape)?0:-1;
    }
    if(step==25){
        return !v.hasMarkedText && [screenText(v) hasSuffix:@"8"] && wbLocalIMEKey(v,kVK_ANSI_9)?0:-1;
    }
    if(step==26)return 0;
    if(step==27){
        NSString *screen=screenText(v);
        BOOL retained=[screen hasSuffix:@"89"] && !v.hasMarkedText && wbFocused(v);
        fprintf(stderr,"Pinyin table focus_roundtrip=%d\n",retained);
        return retained?0:-1;
    }
    if(step>=28 && step<=32){
        if(step>28 && !v.hasMarkedText)return -1;
        return wbLocalIMEKey(v,sequence[step-27])?0:-1;
    }
    if(step==33){
        // This configuration also has Control-X > Command-F. While Pinyin
        // consumes Control-X, the leader must not become a pending chord.
        if(!v.hasMarkedText || wb_terminal_key_context(ptr))return -1;
        for(int up=0;up<2;up++){
            CGEventRef raw=CGEventCreateKeyboardEvent(NULL,kVK_ANSI_X,!up);
            if(!raw)return -1;
            CGEventSetFlags(raw,kCGEventFlagMaskControl);
            NSEvent *key=[NSEvent eventWithCGEvent:raw];
            CFRelease(raw);
            if(!key || v.window.firstResponder!=v)return -1;
            if(up)[v keyUp:key];
            else if(![v performKeyEquivalent:key])return -1;
        }
        return 0;
    }
    if(step==34)return 0;
    if(step==35){
        BOOL suffix=[screenText(v) hasSuffix:@"89shi"];
        BOOL consumed=!v.hasMarkedText && !wb_terminal_key_context(ptr) && suffix && wbFocused(v);
        fprintf(stderr,"Pinyin table control_consumed=%d marked=%d sequence=%d text=%d focus=%d\n",
                consumed,v.hasMarkedText,wb_terminal_key_context(ptr),suffix,wbFocused(v));
        restoreInput(v);
        return consumed?1:-1;
    }
    return -1;
}

// Exercise real IME candidate traversal independently of the page-key test.
// Compare the round trip, unchanged baseline and forward selection inside
// the cat terminal. The actual candidate text never leaves the test window.
static int wbCandidateNavigation(WBTerminal *view,unsigned tick){
    enum { count=12, first=2*count+3, second=first+3, end=second+count+3 };
    unsigned i=tick/2;
    if(tick%2)return 0;
    if(i<end){
        unsigned group=i<first?0:i<second?1:2;
        unsigned pos=i-(group==0?0:group==1?first:second);
        if(view.testCommit || view.hasMarkedText!=(pos!=0) || view.commits!=group)return -1;
        unsigned short key=pos==0?kVK_ANSI_N:pos==1?kVK_ANSI_I:
            (i+1==first || i+1==second || i+1==end)?kVK_Space:
            pos<2+count?kVK_RightArrow:kVK_LeftArrow;
        if(!wbLocalIMEKey(view,key))return -1;
        return 0;
    }
    NSString *shown=screenText(view);
    if(i>end+15 || view.invalidRects || view.commits!=3 || view.hasMarkedText)return -1;
    if(shown.length<3)return 0;
    if(shown.length!=3 || !view.rects)return -1;
    for(unsigned n=0;n<3;n++){
        unichar c=[shown characterAtIndex:n];
        if(c<0x3400 || c>0x9fff)return -1;
    }
    BOOL back=[shown characterAtIndex:0]==[shown characterAtIndex:1];
    BOOL moved=[shown characterAtIndex:1]!=[shown characterAtIndex:2];
    fprintf(stderr,"IME arrows distance=%d moved=%d back=%d commits=%u rects=%u invalid=%u\n",
            count,moved,back,view.commits,view.rects,view.invalidRects);
    return moved && back?1:-1;
}
// The first Page Down opens the compact candidate strip into a grid.
// Only the next Page Down moves off the first page. Test both transitions,
// the reverse transitions and the committed text independently.
static int wbCandidatePages(WBTerminal *v,unsigned elapsed,NSString *prefix){
    static const unsigned short keys[]={
        kVK_ANSI_S,kVK_ANSI_H,kVK_ANSI_I,kVK_PageDown,kVK_PageDown,kVK_PageUp,kVK_PageUp,kVK_ANSI_1,
        kVK_ANSI_S,kVK_ANSI_H,kVK_ANSI_I,kVK_ANSI_1,
        kVK_ANSI_S,kVK_ANSI_H,kVK_ANSI_I,kVK_PageDown,kVK_ANSI_1,
        kVK_ANSI_S,kVK_ANSI_H,kVK_ANSI_I,kVK_PageDown,kVK_PageDown,kVK_ANSI_1
    };
    const unsigned count=sizeof(keys)/sizeof(*keys), interval=4;
    unsigned i=elapsed/interval;
    if(v.stable<5 || v.testCommit || v.invalidRects || i>count+5){
        fprintf(stderr,"IME paging stopped index=%u stable=%u rects=%u invalid=%u\n",i,v.stable,v.rects,v.invalidRects);
        return -1;
    }
    if(i<count && elapsed%interval!=0)return 0;
    if(!elapsed){
        NSMutableSet *visible=[NSMutableSet set];
        for(NSWindow *w in NSApp.windows)if(w.visible)[visible addObject:@(w.windowNumber)];
        v.imeBaseline=visible;
    }
    if(i<count){
        unsigned short code=keys[i];
        unsigned commits=51;
        for(unsigned j=0;j<i;j++)if(keys[j]==kVK_ANSI_1)commits++;
        if(v.hasMarkedText!=(code!=kVK_ANSI_S) || v.commits!=commits){
            fprintf(stderr,"IME paging interrupted index=%u marked=%d commits=%u\n",i,v.hasMarkedText,v.commits);
            return -1;
        }
        if(code==kVK_PageDown || code==kVK_PageUp || code==kVK_ANSI_1){
            // Only observe the test application's own windows. No candidate
            // strings, screen pixels or window titles are read.
            CGFloat height=0;
            for(NSWindow *w in NSApp.windows){
                if(!w.visible || [v.imeBaseline containsObject:@(w.windowNumber)])continue;
                if(height>0)return -1;
                height=w.frame.size.height;
            }
            BOOL expanded=keys[i-1]!=kVK_ANSI_I && !(keys[i-1]==kVK_PageUp && keys[i-2]==kVK_PageUp);
            if(!v.candidateCompact)v.candidateCompact=height;
            if(expanded && !v.candidateExpanded)v.candidateExpanded=height;
            fprintf(stderr,"IME paging index=%u expanded=%d height=%.1f\n",i,expanded,height);
            if(height<=0 || (expanded ? height<=v.candidateCompact : height!=v.candidateCompact))return -1;
        }
        if(getenv("WB_PINYIN_EQUALS")){
            if(code==kVK_PageDown)code=kVK_ANSI_Equal;
            if(code==kVK_PageUp)code=kVK_ANSI_Minus;
        }else if(getenv("WB_PINYIN_PERIOD")){
            if(code==kVK_PageDown)code=kVK_ANSI_Period;
            if(code==kVK_PageUp)code=kVK_ANSI_Comma;
        }
        return wbLocalIMEKey(v,code)?0:-1;
    }
    NSString *observed=screenText(v);
    if(![observed hasPrefix:prefix] || v.hasMarkedText || v.commits!=55 || !v.candidateExpanded)return -1;
    if(observed.length<prefix.length+4)return 0;
    NSString *suffix=[observed substringFromIndex:prefix.length];
    NSMutableArray<NSString *> *results=[NSMutableArray array];
    [suffix enumerateSubstringsInRange:NSMakeRange(0,suffix.length)
        options:NSStringEnumerationByComposedCharacterSequences
        usingBlock:^(NSString *s,NSRange r,NSRange enclosing,BOOL *stop){[results addObject:s];}];
    BOOL han=results.count==4;
    for(NSString *s in results){
        han=han && [s rangeOfString:@"\\A\\p{Han}\\z" options:NSRegularExpressionSearch].location==0;
    }
    BOOL back=han && [results[0] isEqual:results[1]];
    BOOL opened=han && [results[1] isEqual:results[2]];
    BOOL next=han && ![results[2] isEqual:results[3]];
    fprintf(stderr,"IME candidate expanded=%d next=%d back=%d commits=%u han=%d rects=%u invalid=%u\n",
        opened,next,back,v.commits,han,v.rects,v.invalidRects);
    return back && opened && next?1:-1;
}
int wb_ime_step(void *ptr, unsigned step) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.imeTest || !v.surface || !wb_ready(ptr)){
        fprintf(stderr,"IME terminal unavailable step=%u attached=%d responder=%d\n",
                step,!!v.window,v.window.firstResponder==v);
        return -1;
    }
    NSTextInputContext *ctx=v.inputContext;
    const char *mode=getenv("WB_PINYIN_KEYS");
    bool local=mode!=NULL, verifyPages=local && strcmp(mode,"pages")==0;
    if(local && (!NSApp.active || !v.window.keyWindow)){
        fprintf(stderr,"IME focus lost step=%u active=%d key=%d\n",step,NSApp.active,v.window.keyWindow);
        return -1;
    }
    if(step==0){
        fprintf(stderr,"IME key=%d screens=%lu scale=%.1f available=%d\n",v.window.isKeyWindow,
            (unsigned long)NSScreen.screens.count,v.window.backingScaleFactor,[ctx.keyboardInputSources containsObject:pinyinID]);
        if(!ctx.selectedKeyboardInputSource || ![ctx.keyboardInputSources containsObject:pinyinID]) return -1;
        v.previousInput=ctx.selectedKeyboardInputSource;
        ctx.selectedKeyboardInputSource=pinyinID;
        return 0;
    }
    if(![ctx.selectedKeyboardInputSource isEqual:pinyinID]){
        fprintf(stderr,"IME input source changed step=%u\n",step);
        return -1;
    }
    if(step==1) return 0;
    NSString *target=[@"abc" stringByAppendingString:[@"" stringByPaddingToLength:100 withString:@"中文" startingAtIndex:0]];
    if(local){
        if(step<14)return 0;
        if(!strcmp(mode,"navigation"))return wbCandidateNavigation(v,step-14);
        if(step==14)fprintf(stderr,"IME selected=%d caps=%d\n",[wbInputSourceID() isEqual:pinyinID],(NSEvent.modifierFlags & NSEventModifierFlagCapsLock)!=0);
        // Call only this fixture NSView. Do not post keyboard events globally.
        // No simulated marked-text callbacks, candidate strings or commits.
        static const unsigned short first[]={kVK_ANSI_N,kVK_ANSI_I,kVK_ANSI_Equal,kVK_ANSI_Minus,
            kVK_Escape,kVK_ANSI_A,kVK_ANSI_B,kVK_ANSI_C,kVK_Return};
        static const unsigned short group[]={kVK_ANSI_Z,kVK_ANSI_H,kVK_ANSI_O,kVK_ANSI_N,kVK_ANSI_G,
            kVK_ANSI_W,kVK_ANSI_E,kVK_ANSI_N,kVK_Space};
        unsigned index=step-14;
        if(verifyPages && index>=470)return wbCandidatePages(v,index-470,target);
        if(index<459){
            unsigned i=index%9;
            unsigned short code=index<9?first[i]:group[i];
            if(v.testCommit || (!i && v.hasMarkedText))return -1;
            if(index==2 && !v.hasMarkedText){fprintf(stderr,"IME no marked text marks=%u commits=%u active=%d\n",v.marks,v.commits,ctx==NSTextInputContext.currentInputContext);return -1;}
            if(!wbLocalIMEKey(v,code))return -1;
        }
        if(index>495)return -1;
    }
    NSString *observed=screenText(v);
    if(!observed) return -1;
    if(v.lastCount!=observed.length){
        v.lastCount=observed.length;
        fprintf(stderr,"IME length=%lu prefix=%d marks=%u commits=%u rects=%u invalid=%u\n",
            (unsigned long)observed.length,[target hasPrefix:observed],v.marks,v.commits,v.rects,v.invalidRects);
    }
    if(![observed isEqual:target] || v.hasMarkedText) return 0;
    if(v.marks<50 || v.commits!=51 || !v.rects || v.invalidRects) return -1;
    if(++v.stable==5)fprintf(stderr,"IME groups=50 exact=true\n");
    return v.stable>=5 && !verifyPages ? 1 : 0;
}

// No keystroke logging. Only inspect the known fixtures in the cat test.
void wb_keyboard_check(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || !v.window) return;
    NSString *s=screenText(v);
    BOOL full=(v.window.styleMask & NSWindowStyleMaskFullScreen)!=0;
    BOOL unicode=[s containsString:@"输入🙂"] && [[s precomposedStringWithCanonicalMapping] containsString:@"é"];
    BOOL option=[s containsString:@"å"] || [s containsString:@"ø"];
    BOOL repeated=[s containsString:@"jjj"];
    NSSize b=[v convertSizeToBacking:v.bounds.size];
    ghostty_surface_size_s size=ghostty_surface_size(v.surface);
    BOOL aligned=abs((int)size.width_px-(int)round(b.width))<2 && abs((int)size.height_px-(int)round(b.height))<2;
    fprintf(stderr,"KEY full=%d aligned=%d unicode=%d option=%d repeat=%d\n",full,aligned,unicode,option,repeated);
}

// Observe the exact structures passed to Ghostty without emitting arrows
// or Return into the fixture PTY or posting events to other applications.
static void wbKeyboardProbe(WBTerminal *v) {
    NSEvent *(^event)(unsigned short, NSString *, NSEventModifierFlags) =
        ^NSEvent *(unsigned short code, NSString *text, NSEventModifierFlags flags){
            return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                characters:text charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
        };
    ghostty_input_action_e action=GHOSTTY_ACTION_RELEASE;
    NSEventModifierFlags right=NSEventModifierFlagOption|NX_DEVICERALTKEYMASK;
    BOOL sided=wbModifierAction(kVK_RightOption,right,&action) && action==GHOSTTY_ACTION_PRESS &&
        wbModifierAction(kVK_RightOption,NSEventModifierFlagOption,&action) && action==GHOSTTY_ACTION_RELEASE &&
        wbModifierAction(kVK_RightShift,NSEventModifierFlagShift|NX_DEVICERSHIFTKEYMASK,&action) &&
        action==GHOSTTY_ACTION_PRESS && !wbModifierAction(kVK_ANSI_A,right,&action);
    NSEvent *option=event(kVK_ANSI_A,@"å",right);
    ghostty_input_mods_e actual=ghostty_surface_key_translation_mods(v.surface,mods(option));
    NSEvent *configured=wbTranslationEvent(option,actual);
    NSEvent *alt=wbTranslationEvent(option,GHOSTTY_MODS_NONE);
    ghostty_input_key_s key=wbTerminalKeyEvent(option,alt,GHOSTTY_ACTION_PRESS);
    BOOL translation=option && alt && configured && wbTranslationEvent(option,mods(option))==option &&
        (key.mods&GHOSTTY_MODS_ALT) && (key.mods&GHOSTTY_MODS_ALT_RIGHT) &&
        !(key.consumed_mods&GHOSTTY_MODS_ALT) && !(alt.modifierFlags&NSEventModifierFlagOption) &&
        (configured.modifierFlags&NSEventModifierFlagOption)==(actual&GHOSTTY_MODS_ALT?NSEventModifierFlagOption:0);
    __block NSUInteger count=0;
    __block BOOL valid=YES;
    NSEvent *arrow=event(kVK_RightArrow,@"\uf703",0);
    wbSendTranslated(arrow,arrow,YES,NO,@[@"中",@"文"],^(ghostty_input_key_s k){
        if(count<2)valid &= !k.keycode && !k.mods && !k.composing && k.text && !strcmp(k.text,count?"文":"中");
        else valid &= k.keycode==kVK_RightArrow && !k.text && !k.composing;
        count++;
    });
    BOOL replay=valid && count==3 && wbReplayAfterCommit(event(kVK_UpArrow,@"\uf700",0)) &&
        wbReplayAfterCommit(event(kVK_DownArrow,@"\uf701",0)) &&
        !wbReplayAfterCommit(event(kVK_LeftArrow,@"\uf702",0)) &&
        wbReplayAfterCommit(event(kVK_LeftArrow,@"\uf702",NSEventModifierFlagShift));
    count=0;
    NSEvent *enter=event(kVK_Return,@"\r",0);
    WBTerminalKeySink sink=^(ghostty_input_key_s k){
        valid &= !k.keycode && !k.mods && !k.composing && k.text && !strcmp(k.text,"中文");
        count++;
    };
    wbSendTranslated(enter,enter,YES,NO,@[@"中文",@"\r"],sink);
    wbSendTranslated(enter,enter,YES,YES,@[],sink);
    NSEvent *escape=event(kVK_Escape,@"\033",0);
    wbSendTranslated(escape,escape,YES,NO,@[],sink);
    BOOL suppress=valid && count==1;
    fprintf(stderr,"Keys sided=%d translation=%d replay=%d suppress=%d\n",sided,translation,replay,suppress);
}

// Check the AppKit composition callback sequence and actual PTY independently
// of the machine's active IME. This does not verify system candidate selection.
static void wbLocalCompositionReplay(WBTerminal *v) {
    fprintf(stderr,"Replay eligibility active=%d key=%d ready=%d marked=%d commits=%d\n",NSApp.active,v.window.keyWindow,wb_ready((__bridge void *)v),v.hasMarkedText,v.keyCommits!=nil);
    if(!testing || !v.surface || !wbFocused(v) || v.hasMarkedText || v.keyCommits)return;
    NSRange replacement=NSMakeRange(NSNotFound,0);
    BOOL (^replay)(unsigned short, NSString *, NSString *)=
        ^BOOL(unsigned short code,NSString *text,NSString *commit){
            if(!v.surface || !wbFocused(v) || !v.hasMarkedText)return NO;
            v.testCommit=commit;
            for(int i=0;i<2;i++){
                NSEvent *event=[NSEvent keyEventWithType:i?NSEventTypeKeyUp:NSEventTypeKeyDown
                    location:NSZeroPoint modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                    windowNumber:v.window.windowNumber context:nil characters:text
                    charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
                if(i)[v keyUp:event];else [v keyDown:event];
            }
            v.testCommit=nil;
            return wbFocused(v) && v.hasMarkedText==(commit.length==0 && code!=kVK_Escape);
        };
    [v insertText:@"WB-COMPOSE-" replacementRange:replacement];
    [v setMarkedText:@"ni" selectedRange:NSMakeRange(2,0) replacementRange:replacement];
    if(!replay(kVK_ANSI_Equal,@"=",@"") || !replay(kVK_ANSI_Minus,@"-",@"") ||
       !replay(kVK_Escape,@"\033",@""))return;
    [v setMarkedText:@"abc" selectedRange:NSMakeRange(3,0) replacementRange:replacement];
    if(!replay(kVK_Return,@"\r",@"abc"))return;
    for(int i=0;i<50;i++){
        [v setMarkedText:@"zhongwen" selectedRange:NSMakeRange(8,0) replacementRange:replacement];
        if(!replay(kVK_Space,@" ",@"中文"))return;
    }
    [v insertText:@"-COMPLETE" replacementRange:replacement];
    NSString *expected=[@"" stringByPaddingToLength:100 withString:@"中文" startingAtIndex:0];
    v.testReplay=[NSString stringWithFormat:@"WB-COMPOSE-abc%@-COMPLETE",expected];
    fprintf(stderr,"Replay callbacks expected=%zu\n",(size_t)v.testReplay.length);
}

// Feed repeat events directly to the fixture view. No key is sent to macOS.
void wb_repeat_test(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !wb_ready(ptr)) return;
    wbKeyboardProbe(v);
    for(int i=0;i<8;i++){
        [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
           modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
           windowNumber:v.window.windowNumber context:nil characters:@"j"
           charactersIgnoringModifiers:@"j" isARepeat:i!=0 keyCode:38]];
    }
    [v keyUp:[NSEvent keyEventWithType:NSEventTypeKeyUp location:NSZeroPoint
        modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
        windowNumber:v.window.windowNumber context:nil characters:@"j"
        charactersIgnoringModifiers:@"j" isARepeat:NO keyCode:38]];
    NSRange replacement=NSMakeRange(NSNotFound,0);
    [v setMarkedText:@"zhongwen" selectedRange:NSMakeRange(8,0) replacementRange:replacement];
    NSRect caret=[v firstRectForCharacterRange:NSMakeRange(0,0) actualRange:NULL];
    NSRect frame=[v.window convertRectToScreen:[v convertRect:v.bounds toView:nil]];
    if(!v.hasMarkedText || v.selectedRange.location!=8 || caret.size.width!=0 || caret.size.height<=0
        || !NSIntersectsRect(NSInsetRect(caret,-0.5,0),frame))return;
    [v insertText:[[NSAttributedString alloc] initWithString:@"中文"] replacementRange:replacement];
    unichar smile[]={0xd83d,0xde42};
    for(int i=0;i<2;i++) [v insertText:[NSString stringWithCharacters:smile+i length:1] replacementRange:replacement];
    [v insertText:@"e\u0301" replacementRange:replacement];
    [v setMarkedText:@"quxiao" selectedRange:NSMakeRange(6,0) replacementRange:replacement];
    [v unmarkText];
    if(!v.hasMarkedText)fprintf(stderr,"Composition rect=true cancelled=true\n");
    wbLocalCompositionReplay(v);
}

// Count only pixels belonging to the test surface. Do not capture the screen.
// Read only a test pane's own IOSurface and private clipboard.
bool wb_runtime_sample(void *ptr,unsigned step,const char *action,uint64_t *out){
    if(!testing||!getenv("WB_RUNTIME_TEST"))return false;
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    CGImageRef image=wbPaneImage(v,4096,4096);
    if(!image)return false;
    size_t width=CGImageGetWidth(image),height=CGImageGetHeight(image);
    CGContextRef ctx=CGBitmapContextCreate(NULL,width,height,8,0,NSColorSpace.sRGBColorSpace.CGColorSpace,
        kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
    if(ctx){
        CGContextDrawImage(ctx,CGRectMake(0,0,width,height),image);
        const uint8_t *data=CGBitmapContextGetData(ctx);
        size_t stride=CGBitmapContextGetBytesPerRow(ctx);
        uint64_t hash=14695981039346656037ULL;
        for(size_t y=0;y<height;y++){
            const uint8_t *p=data+y*stride;
            for(size_t x=0;x<width;x++,p+=4){
                uint32_t rgba;
                memcpy(&rgba,p,4);
                hash=(hash^rgba)*1099511628211ULL;
                out[1]+=p[0];out[2]+=p[1];out[3]+=p[2];out[4]+=p[3];
            }
        }
        out[0]=hash;
        CGContextRelease(ctx);
    }
    CGImageRelease(image);
    if(!ctx)return false;
    out[8]=v.initialSize.width;
    out[9]=v.initialSize.height;
    out[10]=v.scrollState.total-v.scrollState.len-v.scrollState.offset;
    out[11]=(v.lastNotice!=nil)+2*(wbBindingCount==1 && wbBindings[0].handle!=NULL)+4*(v.clip!=nil);
    if(!strcmp(action,"@slow") && step>1){
        ghostty_surface_size_s size=ghostty_surface_size(v.surface);
        ghostty_surface_mouse_pos(v.surface,3.5*size.cell_width_px/v.window.backingScaleFactor,0.5*size.cell_height_px/v.window.backingScaleFactor,0);
        if(step==2){
            ghostty_surface_mouse_button(v.surface,GHOSTTY_MOUSE_PRESS,GHOSTTY_MOUSE_LEFT,0);
            ghostty_surface_mouse_button(v.surface,GHOSTTY_MOUSE_RELEASE,GHOSTTY_MOUSE_LEFT,0);
        }
    }
    if(step==2 && !strcmp(action,"@tail")){
        [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
            characters:@"a" charactersIgnoringModifiers:@"a" isARepeat:NO keyCode:kVK_ANSI_A]];
    }
    if(step==4 && !strcmp(action,"@notify"))[v.window makeFirstResponder:v];
    if(step==1 && action[0]=='@'){
        if(!strcmp(action,"@clear")){
            [filePasteboard() clearContents];
        }else if(!strcmp(action,"@paste")){
            ghostty_surface_paste_text(v.surface,"line1\nline2",11);
            if(v.clip){
                out[11]|=4;
                wb_clip_finish((__bridge void *)v,v.clip.token,false,false);
            }
        }else if(!strcmp(action,"@notify")){
            [v.window makeFirstResponder:v.window.contentView];
            ghostty_surface_text(v.surface,"n",1);
        }else if(!strcmp(action,"@focus")){
            if(!v.window.keyWindow)return false;
            if(![v.window makeFirstResponder:v.window.contentView])return false;
            v.hoverFocus=NO;
            [v mouseMoved:[NSEvent mouseEventWithType:NSEventTypeMouseMoved location:[v convertPoint:NSMakePoint(20,20) toView:nil]
                modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                eventNumber:0 clickCount:0 pressure:0]];
            fprintf(stderr,"Pointer focus enabled=%d key=%d responder=%d hover=%d\n",wbFollowMouse,v.window.keyWindow,v.window.firstResponder==v,v.hoverFocus);
            out[11]|=8*v.hoverFocus;
            [v.window makeFirstResponder:v];
        }else if(!strcmp(action,"@scroll") || !strcmp(action,"@tail")){
            ghostty_surface_mouse_scroll(v.surface,0,1,0);
        }else if(!strcmp(action,"@option") || !strcmp(action,"@control")){
            BOOL opt=!strcmp(action,"@option");
            NSEvent *event=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:opt?(NSEventModifierFlagOption|NX_DEVICELALTKEYMASK):(NSEventModifierFlagControl|NX_DEVICELCTLKEYMASK)
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                characters:opt?@"å":@"\001" charactersIgnoringModifiers:@"a" isARepeat:NO keyCode:kVK_ANSI_A];
            [v keyDown:event];
        }else if(!strcmp(action,"@key")){
            [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                characters:@"a" charactersIgnoringModifiers:@"a" isARepeat:NO keyCode:kVK_ANSI_A]];
        }else{
            ghostty_surface_size_s size=ghostty_surface_size(v.surface);
            double scale=v.window.backingScaleFactor;
            ghostty_input_mods_e mods=strstr(action,"shift")?GHOSTTY_MODS_SHIFT:0;
            ghostty_surface_mouse_pos(v.surface,3.5*size.cell_width_px/scale,0.5*size.cell_height_px/scale,mods);
            if(strcmp(action,"@hover")){
                ghostty_input_mouse_button_e b=strstr(action,"right")?GHOSTTY_MOUSE_RIGHT:
                    strstr(action,"middle")?GHOSTTY_MOUSE_MIDDLE:GHOSTTY_MOUSE_LEFT;
                for(int i=0;i<(strstr(action,"double")?2:1);i++){
                    ghostty_surface_mouse_button(v.surface,GHOSTTY_MOUSE_PRESS,b,mods);
                    ghostty_surface_mouse_button(v.surface,GHOSTTY_MOUSE_RELEASE,b,mods);
                }
            }
        }
    }
    NSString *clip=[filePasteboard() stringForType:NSPasteboardTypeString];
    out[5]=clip.length;
    out[6]=[clip containsString:@"V7"]+2*[clip containsString:@"─"]+4*[clip containsString:@"-"]+8*[clip containsString:@"  "];
    out[7]=v.cursorHidden+2*(v.hoverLink.length>0)+4*ghostty_surface_mouse_captured(v.surface)+8*v.bell;
    return true;
}

bool wb_fixture_colors(void *ptr,const uint32_t *colors,uint32_t *counts,size_t count){
    if(!testing || !getenv("WB_PIXEL_TEST") || count>16)return false;
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    CGImageRef image=wbPaneImage(v,4096,4096);
    if(!image)return false;
    size_t width=CGImageGetWidth(image),height=CGImageGetHeight(image);
    CGContextRef ctx=CGBitmapContextCreate(NULL,width,height,8,0,NSColorSpace.sRGBColorSpace.CGColorSpace,
        kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
    if(ctx){
        CGContextDrawImage(ctx,CGRectMake(0,0,width,height),image);
        const uint8_t *data=CGBitmapContextGetData(ctx);
        size_t stride=CGBitmapContextGetBytesPerRow(ctx);
        for(size_t y=0;y<height;y++){
            const uint8_t *p=data+y*stride;
            for(size_t x=0;x<width;x++,p+=4){
                for(size_t i=0;i<count;i++){
                    int c=colors[i];
                    if(abs((int)p[0]-((c>>16)&255))<=10 && abs((int)p[1]-((c>>8)&255))<=10 &&
                       abs((int)p[2]-(c&255))<=10 && p[3]>=248){counts[i]++;break;}
                }
            }
        }
        CGContextRelease(ctx);
    }
    CGImageRelease(image);
    return ctx!=NULL;
}
bool wb_fixture_history_state(void *ptr,uint64_t *values){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !getenv("WB_SURFACE_OPTIONS") || !v.surface || !v.window)return false;
    ghostty_action_scrollbar_s state=v.scrollState;
    if(!state.len || state.total<state.len)return false;
    values[0]=state.total-state.len;
    values[1]=state.offset;
    values[2]=v.scrollOverlay && !v.scrollOverlay.hidden && v.scrollOverlay.hasVerticalScroller;
    return true;
}
// Click inside a wide, quoted filename rendered by the fixture PTY.
bool wb_fixture_hover_link(void *ptr,uint8_t kind){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.window || !v.surface)return false;
    if(kind==3)return v.pointer==NSCursor.pointingHandCursor;
    if(!kind){ghostty_surface_mouse_pos(v.surface,-1,-1,GHOSTTY_MODS_NONE);return true;}
    ghostty_surface_size_s size=ghostty_surface_size(v.surface);
    double scale=v.window.backingScaleFactor,left=0,baseline=0;
    if(!size.columns||!readCells(v,0,0,0,&left,&baseline))return false;
    for(int row=(int)size.rows-1;row>=0;--row){
        NSString *line=readCells(v,row,row,size.columns-1,NULL,NULL);
        if(![line hasPrefix:(kind==1?@"HOVER-LABEL":@"https://example.invalid/")])continue;
        ghostty_surface_mouse_pos(v.surface,left+3.5*size.cell_width_px/scale,(row+0.5)*size.cell_height_px/scale+6,GHOSTTY_MODS_SUPER);
        return true;
    }
    return false;
}
bool wb_test_path_click(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing||!v.surface||!v.window||!v.projectRoot)return false;
    ghostty_surface_size_s size=ghostty_surface_size(v.surface);
    double scale=v.window.backingScaleFactor, left,baseline;
    if(!size.columns||!readCells(v,0,0,0,&left,&baseline))return false;
    for(int row=0;row<size.rows;row++){
        NSString *line=readCells(v,row,row,size.columns-1,NULL,NULL);
        if(![line containsString:@"跳转 验证.txt"])continue;
        NSPoint point=NSMakePoint(left+6.5*size.cell_width_px/scale,v.bounds.size.height-(row+0.5)*size.cell_height_px/scale-6);
        point=[v convertPoint:point toView:nil];
        for(int i=0;i<2;i++){
            NSEvent *e=[NSEvent mouseEventWithType:i?NSEventTypeLeftMouseUp:NSEventTypeLeftMouseDown
                location:point modifierFlags:NSEventModifierFlagCommand timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:v.window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
            if(i)[v mouseUp:e];else [v mouseDown:e];
        }
        return v.pathResult!=nil && !v.pathPressed;
    }
    return false;
}

bool wb_dismiss_finished(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.window || !v.surface || !ghostty_surface_process_exited(v.surface))return false;
    [v keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber
        context:nil characters:@" " charactersIgnoringModifiers:@" " isARepeat:NO keyCode:49]];
    return true;
}

// Deliver Escape only to the fixture's own focused Diff. Wait until the
// current GPUI update has returned before entering its key dispatcher.
bool wb_fixture_diff_escape(void *ptr,bool deliver){
    WBSourceView *view=wb_source(ptr);
    NSWindow *window=view.window;
    if(!testing || !view.diffStyle || view.editable || !window.visible ||
       window.firstResponder!=view || view.hiddenOrHasHiddenAncestor || window.attachedSheet){
        if(testing && deliver)fprintf(stderr,"Diff escape ready=0 visible=%d hidden=%d focused=%d sheet=%d diff=%d editable=%d\n",window.visible,view.hiddenOrHasHiddenAncestor,window.firstResponder==view,window.attachedSheet!=nil,view.diffStyle,view.editable);
        return false;
    }
    if(!deliver)return true;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!window.visible || window.firstResponder!=view || view.window!=window || window.attachedSheet)return;
        for(NSEventType type=NSEventTypeKeyDown;type<=NSEventTypeKeyUp;type++){
            NSEvent *event=[NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:0
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil
                characters:@"\033" charactersIgnoringModifiers:@"\033" isARepeat:NO keyCode:kVK_Escape];
            [window sendEvent:event];
        }
        fprintf(stderr,"Git native_diff_escape=true\n");
    });
    return true;
}

// Use the actual AppKit key-equivalent path, without posting system events.
// The debug runner supplies an empty profile and a loopback Responses server.
bool wb_fixture_question_key(void *ptr, const char *action){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !getenv("WB_CLI_QUESTION") || !wb_fixture_local_responder(ptr))return false;
    if(!strcmp(action,"plan") || !strcmp(action,"prompt")){
        [v insertText:!strcmp(action,"plan")?@"/plan":@"wb-local-question-fixture"
             replacementRange:NSMakeRange(NSNotFound,0)];
        return true;
    }
    BOOL shift=!strncmp(action,"shift-",6);
    if(shift)action+=6;
    unsigned short code;
    NSString *text;
    NSEventModifierFlags flags=NSEventModifierFlagFunction|NSEventModifierFlagNumericPad;
    if(!strcmp(action,"left")){code=kVK_LeftArrow;text=@"\uf702";}
    else if(!strcmp(action,"right")){code=kVK_RightArrow;text=@"\uf703";}
    else if(!strcmp(action,"down")){code=kVK_DownArrow;text=@"\uf701";}
    else if(!strcmp(action,"enter")){code=kVK_Return;text=@"\r";flags=0;}
    else return false;
    if(shift)flags|=NSEventModifierFlagShift;
    for(int phase=0;phase<2;phase++){
        NSEvent *e=[NSEvent keyEventWithType:phase?NSEventTypeKeyUp:NSEventTypeKeyDown
            location:NSZeroPoint modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:v.window.windowNumber context:nil characters:text
            charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
        if(phase)[v keyUp:e];
        else if(![v performKeyEquivalent:e])[v keyDown:e];
    }
    return true;
}

// Local responder test. No keystrokes are posted outside the fixture view.
bool wb_fixture_equivalent(void *ptr,uint32_t step){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || v.hasMarkedText)return false;
    // Start and close a separate recording on the other PTY without focusing it.
    if(step==0 || step==5){
        if(step==5 && ![screenText(v) containsString:@"EQUIV-READY"])return false;
        ghostty_surface_text(v.surface,step==0?"!keys!":"!end!",step==0?6:5);
        return true;
    }
    if(!wb_ready(ptr))return false;
    if(step==1){
        // Before enabling the Kitty protocol, check the raw UTF-8 bytes
        // from a normal commit, an uninterrupted pair and combining text.
        NSRange replacement=NSMakeRange(NSNotFound,0);
        [v setMarkedText:@"zhong" selectedRange:NSMakeRange(5,0) replacementRange:replacement];
        [v insertText:[[NSAttributedString alloc] initWithString:@"中"] replacementRange:replacement];
        unichar emoji[]={0xd83d,0xde42};
        for(int i=0;i<2;i++)
            [v insertText:[NSString stringWithCharacters:emoji+i length:1] replacementRange:replacement];
        [v insertText:@"e\u0301" replacementRange:replacement];
        NSPasteboard *board=[NSPasteboard pasteboardWithUniqueName];
        @try {
            if(![board setString:@"拖入" forType:NSPasteboardTypeString])return false;
            WBTerminalFixtureDrag *drag=[WBTerminalFixtureDrag new];
            drag.draggingPasteboard=board;
            id<NSDraggingInfo> sender=(id<NSDraggingInfo>)drag;
            if(!wbCheckDropAfterComposition(v,sender) ||
               [v draggingUpdated:sender]!=NSDragOperationCopy || ![v performDragOperation:sender])return false;
        } @finally {
            [board releaseGlobally];
        }
        // Queue the delimiter behind the same asynchronous paste path as Finder.
        dispatch_async(dispatch_get_main_queue(),^{
            if(v.surface)ghostty_surface_text(v.surface,"!arrows!",8);
        });
        return true;
    }
    if(step==2){
        if(![screenText(v) containsString:@"ARROWS-READY"])return false;
        // With no selection these performable bindings must reach the PTY.
        const unsigned short codes[]={kVK_LeftArrow,kVK_RightArrow,kVK_UpArrow,kVK_DownArrow};
        NSArray *names=@[@"\uf702",@"\uf703",@"\uf700",@"\uf701"];
        for(int i=0;i<4;i++){
            for(int phase=0;phase<3;phase++){
                NSEvent *e=[NSEvent keyEventWithType:phase==2?NSEventTypeKeyUp:NSEventTypeKeyDown
                    location:NSZeroPoint modifierFlags:NSEventModifierFlagShift|NSEventModifierFlagFunction|NSEventModifierFlagNumericPad
                    timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
                    characters:names[i] charactersIgnoringModifiers:names[i] isARepeat:phase==1 keyCode:codes[i]];
                if(phase==2)[v keyUp:e];
                else if(![v performKeyEquivalent:e])[v keyDown:e];
            }
        }
        ghostty_surface_text(v.surface,"!keys!",6);
        return true;
    }
    if(step==4){
        NSString *screen=screenText(v);
        if(![screen containsString:@"EQUIV-END"])return false;
        fprintf(stderr,"Equivalent response=%s\n",screen.UTF8String);
        return true;
    }
    if(step!=3 || ![screenText(v) containsString:@"EQUIV-READY"])return false;
    fprintf(stderr,"Equivalent arrows=%d\n",[screenText(v) containsString:@"arrows=true"]);
    fprintf(stderr,"Equivalent utf8=%d\n",[screenText(v) containsString:@"EQUIV-READY utf8=true"]);
    NSEvent *(^key)(NSEventType,NSTimeInterval) = ^NSEvent *(NSEventType type,NSTimeInterval stamp) {
        return [NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand
            timestamp:stamp windowNumber:v.window.windowNumber context:nil
            characters:@"." charactersIgnoringModifiers:@"." isARepeat:NO keyCode:kVK_ANSI_Period];
    };
    NSEvent *synthetic=key(NSEventTypeKeyDown,0);
    BOOL zero=![v performKeyEquivalent:synthetic] && ![v performKeyEquivalent:synthetic];
    NSTimeInterval t=NSProcessInfo.processInfo.systemUptime;
    BOOL stale=![v performKeyEquivalent:key(NSEventTypeKeyDown,t-1)];
    NSEvent *down=key(NSEventTypeKeyDown,t);
    // BASIC derives the Kitty code from the active keyboard layout, even
    // for synthetic events with "." in charactersIgnoringModifiers.
    NSString *base=[down charactersByApplyingModifiers:0];
    if(base.length!=1)return false;
    unsigned period=[base characterAtIndex:0];
    fprintf(stderr,"Equivalent layout period=%u\n",period);
    NSString *header=[NSString stringWithFormat:@"%u!",period];
    ghostty_surface_text(v.surface,header.UTF8String,header.length);
    BOOL first=![v performKeyEquivalent:down];
    NSEvent *escape=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:v.window.windowNumber context:nil characters:@"\033"
        charactersIgnoringModifiers:@"\033" isARepeat:NO keyCode:kVK_Escape];
    BOOL preserved=![v performKeyEquivalent:escape] && [v matchesPendingCommand:down];
    fprintf(stderr,"Equivalent synthetic_escape=%d\n",preserved);
    BOOL second=[v replayCommandEvent:down];
    BOOL once=![v replayCommandEvent:down];
    BOOL paired=[v.commandPresses containsIndex:down.keyCode];
    if(second)[v keyUp:key(NSEventTypeKeyUp,t+.02)];
    paired=paired && ![v.commandPresses containsIndex:down.keyCode];
    fprintf(stderr,"Equivalent first=%d second=%d zero=%d stale=%d paired=%d\n",first,second,zero,stale,paired);
    NSEvent *(^control)(NSEventType,NSTimeInterval,BOOL) = ^NSEvent *(NSEventType type,NSTimeInterval stamp,BOOL repeat) {
        return [NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:NSEventModifierFlagControl
            timestamp:stamp windowNumber:v.window.windowNumber context:nil
            characters:@"." charactersIgnoringModifiers:@"." isARepeat:repeat keyCode:kVK_ANSI_Period];
    };
    NSEvent *ctrl=control(NSEventTypeKeyDown,t+1,NO);
    NSEvent *held=control(NSEventTypeKeyDown,t+2,YES);
    BOOL pressed=![v performKeyEquivalent:ctrl] && ![v replayCommandEvent:key(NSEventTypeKeyDown,t+1)] &&
        ![v replayCommandEvent:held] && [v replayCommandEvent:ctrl] && ![v replayCommandEvent:ctrl];
    BOOL repeated=![v performKeyEquivalent:held] && [v replayCommandEvent:held] && ![v replayCommandEvent:held];
    if(pressed)[v keyUp:control(NSEventTypeKeyUp,t+3,NO)];
    [v setMarkedText:@"ni" selectedRange:NSMakeRange(2,0) replacementRange:NSMakeRange(NSNotFound,0)];
    BOOL marked=![v performKeyEquivalent:down] && ![v replayCommandEvent:down] && [v.marked isEqual:@"ni"];
    [v unmarkText];
    NSWindow *window=v.window;
    BOOL focus=![v performKeyEquivalent:down] && [v matchesPendingCommand:down] &&
        [window makeFirstResponder:nil] && [window makeFirstResponder:v] && ![v replayCommandEvent:down];
    fprintf(stderr,"Equivalent once=%d ctrl=%d repeated=%d marked=%d focus=%d\n",once,pressed,repeated,marked,focus);
    BOOL (^special)(unsigned short,NSString *)=^BOOL(unsigned short code,NSString *text){
        for(int i=0;i<2;i++){
            NSEvent *e=[NSEvent keyEventWithType:i?NSEventTypeKeyUp:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:NSEventModifierFlagControl timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:window.windowNumber context:nil characters:text charactersIgnoringModifiers:text
                isARepeat:NO keyCode:code];
            if(i)[v keyUp:e];
            else if(![v performKeyEquivalent:e] || [v replayCommandEvent:e])return NO;
        }
        return YES;
    };
    BOOL slash=special(kVK_ANSI_Slash,@"/");
    BOOL enter=special(kVK_Return,@"\r");
    fprintf(stderr,"Equivalent slash=%d enter=%d\n",slash,enter);
    // An explicit empty insertion ends preedit. No callback at all (for
    // example while paging candidates) must keep the same preedit alive.
    NSRange replacement=NSMakeRange(NSNotFound,0);
    [v setMarkedText:@"pinyin" selectedRange:NSMakeRange(6,0) replacementRange:replacement];
    v.keyCommits=[NSMutableArray array];
    [v insertText:[[NSAttributedString alloc] initWithString:@""] replacementRange:replacement];
    BOOL cancelled=!v.hasMarkedText && v.markedRange.location==NSNotFound;
    BOOL consumed=[v.keyCommits isEqualToArray:@[@""]];
    v.keyCommits=nil;
    [v unmarkText];
    // A low surrogate after cancellation must not complete a stale emoji.
    unichar pair[]={0xd83d,0xde42};
    [v setMarkedText:@"x" selectedRange:NSMakeRange(1,0) replacementRange:replacement];
    [v insertText:[NSString stringWithCharacters:pair length:1] replacementRange:replacement];
    BOOL pending=!v.hasMarkedText && v.leadSurrogate==pair[0];
    [v insertText:@"" replacementRange:replacement];
    BOOL cleared=!v.leadSurrogate;
    [v insertText:[NSString stringWithCharacters:pair+1 length:1] replacementRange:replacement];
    fprintf(stderr,"Equivalent empty_cancel=%d consumed=%d split_pending=%d cleared=%d\n",
        cancelled,consumed,pending,cleared);
    ghostty_surface_text(v.surface,"!end!",5);
    return true;
}
