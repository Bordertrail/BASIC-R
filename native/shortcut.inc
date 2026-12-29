// Register one Carbon hot key. The optional recorder is local to the settings
// window and stores only a single virtual key code and modifier mask.
#import <Carbon/Carbon.h>
static EventHotKeyRef wbHot;
static EventHandlerRef wbHotHandler;
static UInt32 wbHotID,wbCombo;
static bool wbShortcutPending;
static id wbRecorder;
static __weak NSWindow *wbRecordingWindow;
static int wbRecorded;
static NSString *wbRecordedCharacter, *wbRecordedKey;
static OSStatus wbHotEvent(EventHandlerCallRef sender,EventRef event,void *context){
    EventHotKeyID key={0};
    if(GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,NULL,sizeof(key),NULL,&key)!=noErr ||
        key.signature!=0x5257434c || key.id!=wbHotID || !wbHot)return eventNotHandledErr;
    if(wbRecordingWindow.isKeyWindow)wbRecorded=-1;
    else wbShortcutPending=true;
    return noErr;
}
void wb_record_end(void){
    if(wbRecorder)[NSEvent removeMonitor:wbRecorder];
    wbRecorder=nil;wbRecordingWindow=nil;wbRecorded=0;
    wbRecordedCharacter=nil;wbRecordedKey=nil;
}
void wb_hot_stop(void){
    wb_record_end();
    if(wbHot)UnregisterEventHotKey(wbHot);
    if(wbHotHandler)RemoveEventHandler(wbHotHandler);
    wbHot=NULL;wbHotHandler=NULL;wbCombo=0;wbShortcutPending=false;
}
bool wb_hot_register(uint32_t combo){
    if(wbHot && wbCombo==combo)return true;
    EventTargetRef target=GetEventDispatcherTarget();
    EventTypeSpec spec={kEventClassKeyboard,kEventHotKeyReleased};
    if(!wbHotHandler && InstallEventHandler(target,wbHotEvent,1,&spec,NULL,&wbHotHandler)!=noErr)return false;
    uint32_t mods=combo>>8;
    uint32_t mask=(mods&1?controlKey:0)|(mods&2?optionKey:0)|(mods&4?cmdKey:0)|(mods&8?shiftKey:0);
    EventHotKeyRef next=NULL;
    EventHotKeyID id={0x5257434c,wbHotID+1};
    if(RegisterEventHotKey(combo&255,mask,id,target,kEventHotKeyExclusive,&next)!=noErr)return false;
    if(wbHot)UnregisterEventHotKey(wbHot);
    wbHot=next;wbHotID=id.id;wbCombo=combo;wbShortcutPending=false;
    return true;
}
bool wb_hot_pending(void){
    bool result=wbShortcutPending;
    wbShortcutPending=false;
    return result;
}
void wb_record_start(void *ptr){
    wb_record_end();
    wbRecordingWindow=[(__bridge NSView *)ptr window];
    wbRecorder=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *e){
        if(!wbRecordingWindow.isKeyWindow||e.window!=wbRecordingWindow)return e;
        if(e.isARepeat||wbRecorded)return nil;
        NSUInteger flags=e.modifierFlags;
        int mods=(flags&NSEventModifierFlagControl?1:0)|(flags&NSEventModifierFlagOption?2:0)|
            (flags&NSEventModifierFlagCommand?4:0)|(flags&NSEventModifierFlagShift?8:0);
        wbRecordedCharacter=e.characters;
        wbRecordedKey=e.charactersIgnoringModifiers;
        wbRecorded=(!mods&&e.keyCode==53)?-1:1+(e.keyCode|(mods<<8));
        return nil;
    }];
}
int wb_record_take(void){
    int value=wbRecordingWindow.isKeyWindow?wbRecorded:-1;
    // Rust decides whether to finish after checking menu and terminal conflicts.
    // Keep the recorder installed if a candidate was rejected.
    if(value<0)wb_record_end();
    else wbRecorded=0;
    return value;
}
static NSString *wbHotCharacters(uint16_t code){
    NSString *key=nil;
    TISInputSourceRef source=TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
    if(!source)return nil;
    CFDataRef data=TISGetInputSourceProperty(source,kTISPropertyUnicodeKeyLayoutData);
    if(data){
        UInt32 dead=0;UniChar chars[8];UniCharCount length=0;
        const UCKeyboardLayout *layout=(const UCKeyboardLayout *)CFDataGetBytePtr(data);
        if(UCKeyTranslate(layout,code,kUCKeyActionDisplay,0,LMGetKbdType(),kUCKeyTranslateNoDeadKeysMask,&dead,8,&length,chars)==noErr && length){
            key=[NSString stringWithCharacters:chars length:length];
        }
    }
    CFRelease(source);
    return key;
}
void wb_hot_label(uint16_t code,void *out,HistoryReceive receive){
    NSData *utf8=[wbHotCharacters(code).uppercaseString dataUsingEncoding:NSUTF8StringEncoding];
    if(utf8.length)receive(out,utf8.bytes,utf8.length);
}
static BOOL wbHistoryUsesMenuKey(NSMenu *menu,NSString *key,NSEventModifierFlags mods){
    const NSEventModifierFlags mask=NSEventModifierFlagShift|NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagCommand;
    for(NSMenuItem *item in menu.itemArray){
        NSString *equivalent=item.keyEquivalent;
        if(equivalent.length && [equivalent.lowercaseString isEqualToString:key]){
            NSEventModifierFlags other=item.keyEquivalentModifierMask&mask;
            if(![equivalent.lowercaseString isEqual:equivalent.uppercaseString] && [equivalent.uppercaseString isEqual:equivalent])
                other|=NSEventModifierFlagShift;
            if(other==mods)return YES;
        }
        if(item.submenu && wbHistoryUsesMenuKey(item.submenu,key,mods))return YES;
    }
    return NO;
}
bool wb_hot_bound(uint32_t combo){
    uint32_t mods=combo>>8;
    NSString *base=wbHotCharacters(combo&255);
    NSString *text=wbRecordedCharacter ?: base;
    NSString *equivalent=wbRecordedKey ?: base;
    wbRecordedCharacter=nil;
    wbRecordedKey=nil;
    ghostty_input_key_s key={
        .action=GHOSTTY_ACTION_PRESS,.keycode=combo&255,
        .mods=(mods&1?GHOSTTY_MODS_CTRL:0)|(mods&2?GHOSTTY_MODS_ALT:0)|
            (mods&4?GHOSTTY_MODS_SUPER:0)|(mods&8?GHOSTTY_MODS_SHIFT:0),
        .unshifted_codepoint=base.length?[base characterAtIndex:0]:0,
        .text=text.UTF8String ?: ""
    };
    if(wbBaseConfig && ghostty_config_key_is_binding(wbBaseConfig,key))return true;
    NSEventModifierFlags flags=(mods&1?NSEventModifierFlagControl:0)|(mods&2?NSEventModifierFlagOption:0)|
        (mods&4?NSEventModifierFlagCommand:0)|(mods&8?NSEventModifierFlagShift:0);
    if(![equivalent.lowercaseString isEqual:equivalent.uppercaseString] && [equivalent.uppercaseString isEqual:equivalent])
        flags|=NSEventModifierFlagShift;
    return equivalent.length && wbHistoryUsesMenuKey(NSApp.mainMenu,equivalent.lowercaseString,flags);
}

// Only the application's persistent domain describes an explicit override.
// The shared language list still participates in normal bundle resolution.
static int wbFixtureLanguage;
int wb_language(bool fixture){
    if(fixture)return wbFixtureLanguage;
    NSString *domain=NSBundle.mainBundle.bundleIdentifier;
    if(!domain)return 0;
    id list=[NSUserDefaults.standardUserDefaults persistentDomainForName:domain][@"AppleLanguages"];
    id first=[list isKindOfClass:NSArray.class]?[list firstObject]:nil;
    return [first isEqual:@"zh-Hans"]?1:[first isEqual:@"en"]?2:0;
}
void wb_set_language(bool fixture,int value){
    if(fixture){wbFixtureLanguage=value;return;}
    if(![NSBundle.mainBundle.bundleIdentifier isEqual:@"dev.rustworkbench.app"])return;
    if(value==0)[NSUserDefaults.standardUserDefaults removeObjectForKey:@"AppleLanguages"];
    else [NSUserDefaults.standardUserDefaults setObject:@[value==1?@"zh-Hans":@"en"] forKey:@"AppleLanguages"];
}
bool wb_english(void){
#ifdef WB_FIXTURES
    // Keep AppKit checks in the same language as the GPUI edit fixture.
    // Avoid writing AppleLanguages in the user's application domain.
    if(testing && (getenv("WB_AX_CHECK") || getenv("WB_MENU_AUDIT")))
        return getenv("WB_FIXTURE_ENGLISH")!=NULL;
#endif
    return [NSBundle.mainBundle.preferredLocalizations.firstObject hasPrefix:@"en"];
}
void wb_settings_style(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    window.appearance=wbWindowStyle();
    window.restorable=NO;
}
