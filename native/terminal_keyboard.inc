#import <Carbon/Carbon.h>
#import <IOKit/hidsystem/IOLLEvent.h>

// Physical macOS virtual key codes, independent of text, layout and IME.
// Empty entries are GHOSTTY_KEY_UNIDENTIFIED. Menus use the same map in reverse.
static const ghostty_input_key_e wbMacKeys[128]={
    [0x00]=GHOSTTY_KEY_A,            [0x01]=GHOSTTY_KEY_S,            [0x02]=GHOSTTY_KEY_D,
    [0x03]=GHOSTTY_KEY_F,            [0x04]=GHOSTTY_KEY_H,            [0x05]=GHOSTTY_KEY_G,
    [0x06]=GHOSTTY_KEY_Z,            [0x07]=GHOSTTY_KEY_X,            [0x08]=GHOSTTY_KEY_C,
    [0x09]=GHOSTTY_KEY_V,            [0x0a]=GHOSTTY_KEY_INTL_BACKSLASH,[0x0b]=GHOSTTY_KEY_B,
    [0x0c]=GHOSTTY_KEY_Q,            [0x0d]=GHOSTTY_KEY_W,            [0x0e]=GHOSTTY_KEY_E,
    [0x0f]=GHOSTTY_KEY_R,            [0x10]=GHOSTTY_KEY_Y,            [0x11]=GHOSTTY_KEY_T,
    [0x12]=GHOSTTY_KEY_DIGIT_1,      [0x13]=GHOSTTY_KEY_DIGIT_2,      [0x14]=GHOSTTY_KEY_DIGIT_3,
    [0x15]=GHOSTTY_KEY_DIGIT_4,      [0x16]=GHOSTTY_KEY_DIGIT_6,      [0x17]=GHOSTTY_KEY_DIGIT_5,
    [0x18]=GHOSTTY_KEY_EQUAL,        [0x19]=GHOSTTY_KEY_DIGIT_9,      [0x1a]=GHOSTTY_KEY_DIGIT_7,
    [0x1b]=GHOSTTY_KEY_MINUS,        [0x1c]=GHOSTTY_KEY_DIGIT_8,      [0x1d]=GHOSTTY_KEY_DIGIT_0,
    [0x1e]=GHOSTTY_KEY_BRACKET_RIGHT,[0x1f]=GHOSTTY_KEY_O,            [0x20]=GHOSTTY_KEY_U,
    [0x21]=GHOSTTY_KEY_BRACKET_LEFT, [0x22]=GHOSTTY_KEY_I,            [0x23]=GHOSTTY_KEY_P,
    [0x24]=GHOSTTY_KEY_ENTER,        [0x25]=GHOSTTY_KEY_L,            [0x26]=GHOSTTY_KEY_J,
    [0x27]=GHOSTTY_KEY_QUOTE,        [0x28]=GHOSTTY_KEY_K,            [0x29]=GHOSTTY_KEY_SEMICOLON,
    [0x2a]=GHOSTTY_KEY_BACKSLASH,    [0x2b]=GHOSTTY_KEY_COMMA,        [0x2c]=GHOSTTY_KEY_SLASH,
    [0x2d]=GHOSTTY_KEY_N,            [0x2e]=GHOSTTY_KEY_M,            [0x2f]=GHOSTTY_KEY_PERIOD,
    [0x30]=GHOSTTY_KEY_TAB,          [0x31]=GHOSTTY_KEY_SPACE,        [0x32]=GHOSTTY_KEY_BACKQUOTE,
    [0x33]=GHOSTTY_KEY_BACKSPACE,    [0x35]=GHOSTTY_KEY_ESCAPE,       [0x36]=GHOSTTY_KEY_META_RIGHT,
    [0x37]=GHOSTTY_KEY_META_LEFT,    [0x38]=GHOSTTY_KEY_SHIFT_LEFT,   [0x39]=GHOSTTY_KEY_CAPS_LOCK,
    [0x3a]=GHOSTTY_KEY_ALT_LEFT,     [0x3b]=GHOSTTY_KEY_CONTROL_LEFT, [0x3c]=GHOSTTY_KEY_SHIFT_RIGHT,
    [0x3d]=GHOSTTY_KEY_ALT_RIGHT,    [0x3e]=GHOSTTY_KEY_CONTROL_RIGHT,[0x40]=GHOSTTY_KEY_F17,
    [0x41]=GHOSTTY_KEY_NUMPAD_DECIMAL,[0x43]=GHOSTTY_KEY_NUMPAD_MULTIPLY,[0x45]=GHOSTTY_KEY_NUMPAD_ADD,
    [0x47]=GHOSTTY_KEY_NUM_LOCK,     [0x48]=GHOSTTY_KEY_AUDIO_VOLUME_UP,[0x49]=GHOSTTY_KEY_AUDIO_VOLUME_DOWN,
    [0x4a]=GHOSTTY_KEY_AUDIO_VOLUME_MUTE,[0x4b]=GHOSTTY_KEY_NUMPAD_DIVIDE,[0x4c]=GHOSTTY_KEY_NUMPAD_ENTER,
    [0x4e]=GHOSTTY_KEY_NUMPAD_SUBTRACT,[0x4f]=GHOSTTY_KEY_F18,          [0x50]=GHOSTTY_KEY_F19,
    [0x51]=GHOSTTY_KEY_NUMPAD_EQUAL, [0x52]=GHOSTTY_KEY_NUMPAD_0,     [0x53]=GHOSTTY_KEY_NUMPAD_1,
    [0x54]=GHOSTTY_KEY_NUMPAD_2,     [0x55]=GHOSTTY_KEY_NUMPAD_3,     [0x56]=GHOSTTY_KEY_NUMPAD_4,
    [0x57]=GHOSTTY_KEY_NUMPAD_5,     [0x58]=GHOSTTY_KEY_NUMPAD_6,     [0x59]=GHOSTTY_KEY_NUMPAD_7,
    [0x5a]=GHOSTTY_KEY_F20,          [0x5b]=GHOSTTY_KEY_NUMPAD_8,     [0x5c]=GHOSTTY_KEY_NUMPAD_9,
    [0x5d]=GHOSTTY_KEY_INTL_YEN,     [0x5e]=GHOSTTY_KEY_INTL_RO,      [0x5f]=GHOSTTY_KEY_NUMPAD_COMMA,
    [0x60]=GHOSTTY_KEY_F5,           [0x61]=GHOSTTY_KEY_F6,           [0x62]=GHOSTTY_KEY_F7,
    [0x63]=GHOSTTY_KEY_F3,           [0x64]=GHOSTTY_KEY_F8,           [0x65]=GHOSTTY_KEY_F9,
    [0x67]=GHOSTTY_KEY_F11,          [0x69]=GHOSTTY_KEY_F13,          [0x6a]=GHOSTTY_KEY_F16,
    [0x6b]=GHOSTTY_KEY_F14,          [0x6d]=GHOSTTY_KEY_F10,          [0x6e]=GHOSTTY_KEY_CONTEXT_MENU,
    [0x6f]=GHOSTTY_KEY_F12,          [0x71]=GHOSTTY_KEY_F15,          [0x72]=GHOSTTY_KEY_INSERT,
    [0x73]=GHOSTTY_KEY_HOME,         [0x74]=GHOSTTY_KEY_PAGE_UP,      [0x75]=GHOSTTY_KEY_DELETE,
    [0x76]=GHOSTTY_KEY_F4,           [0x77]=GHOSTTY_KEY_END,          [0x78]=GHOSTTY_KEY_F2,
    [0x79]=GHOSTTY_KEY_PAGE_DOWN,    [0x7a]=GHOSTTY_KEY_F1,           [0x7b]=GHOSTTY_KEY_ARROW_LEFT,
    [0x7c]=GHOSTTY_KEY_ARROW_RIGHT,  [0x7d]=GHOSTTY_KEY_ARROW_DOWN,   [0x7e]=GHOSTTY_KEY_ARROW_UP,
};
static ghostty_input_key_e wbMacKey(unsigned short code){
    return code<128?wbMacKeys[code]:GHOSTTY_KEY_UNIDENTIFIED;
}

static ghostty_input_mods_e wbInputModifiers(NSEventModifierFlags f) {
    return ((f & NSEventModifierFlagShift)?GHOSTTY_MODS_SHIFT:0) |
           ((f & NSEventModifierFlagControl)?GHOSTTY_MODS_CTRL:0) |
           ((f & NSEventModifierFlagOption)?GHOSTTY_MODS_ALT:0) |
           ((f & NSEventModifierFlagCommand)?GHOSTTY_MODS_SUPER:0) |
           ((f & NSEventModifierFlagCapsLock)?GHOSTTY_MODS_CAPS:0) |
           ((f & NX_DEVICERSHIFTKEYMASK)?GHOSTTY_MODS_SHIFT_RIGHT:0) |
           ((f & NX_DEVICERCTLKEYMASK)?GHOSTTY_MODS_CTRL_RIGHT:0) |
           ((f & NX_DEVICERALTKEYMASK)?GHOSTTY_MODS_ALT_RIGHT:0) |
           ((f & NX_DEVICERCMDKEYMASK)?GHOSTTY_MODS_SUPER_RIGHT:0);
}
static ghostty_input_mods_e mods(NSEvent *event) {
    return wbInputModifiers(event.modifierFlags);
}

static NSString *wbInputSourceID(void) {
    TISInputSourceRef source=TISCopyCurrentKeyboardInputSource();
    if(!source)return nil;
    NSString *identifier=(__bridge NSString *)TISGetInputSourceProperty(source,kTISPropertyInputSourceID);
    CFRelease(source);
    return identifier;
}

// Keep the original NSEvent whenever possible. Input methods use its identity
// and the device-specific bits for dead keys and multi-keystroke composition.
static NSEvent *wbTranslationEvent(NSEvent *event,ghostty_input_mods_e translated) {
    NSEventModifierFlags mask=NSEventModifierFlagShift|NSEventModifierFlagControl|
        NSEventModifierFlagOption|NSEventModifierFlagCommand;
    NSEventModifierFlags flags=(event.modifierFlags & ~mask) |
        (translated&GHOSTTY_MODS_SHIFT ? NSEventModifierFlagShift : 0) |
        (translated&GHOSTTY_MODS_CTRL ? NSEventModifierFlagControl : 0) |
        (translated&GHOSTTY_MODS_ALT ? NSEventModifierFlagOption : 0) |
        (translated&GHOSTTY_MODS_SUPER ? NSEventModifierFlagCommand : 0);
    if(flags==event.modifierFlags)return event;
    return [NSEvent keyEventWithType:event.type location:event.locationInWindow
        modifierFlags:flags timestamp:event.timestamp windowNumber:event.windowNumber context:nil
        characters:[event charactersByApplyingModifiers:flags] ?: @""
        charactersIgnoringModifiers:event.charactersIgnoringModifiers ?: @""
        isARepeat:event.isARepeat keyCode:event.keyCode] ?: event;
}
static ghostty_input_key_s wbTerminalKeyEvent(NSEvent *event,NSEvent *translated,ghostty_input_action_e action) {
    ghostty_input_key_s key={
        .action=action,.keycode=event.keyCode,.mods=mods(event),
        .consumed_mods=wbInputModifiers(translated.modifierFlags & ~(NSEventModifierFlagControl|NSEventModifierFlagCommand))
    };
    if(event.type!=NSEventTypeKeyDown && event.type!=NSEventTypeKeyUp)return key;
    NSString *base=[event charactersByApplyingModifiers:0];
    if(base.length){
        unichar c=[base characterAtIndex:0];
        if(base.length>=2 && CFStringIsSurrogateHighCharacter(c) && CFStringIsSurrogateLowCharacter([base characterAtIndex:1]))
            key.unshifted_codepoint=CFStringGetLongCharacterForSurrogatePair(c,[base characterAtIndex:1]);
        else key.unshifted_codepoint=c;
    }
    return key;
}
static BOOL wbModifierAction(unsigned short code,NSEventModifierFlags flags,ghostty_input_action_e *action) {
    NSEventModifierFlags mask;
    switch(code){
        case kVK_CapsLock:mask=NSEventModifierFlagCapsLock;break;
        case kVK_Shift:mask=NSEventModifierFlagShift;break;
        case kVK_Control:mask=NSEventModifierFlagControl;break;
        case kVK_Option:mask=NSEventModifierFlagOption;break;
        case kVK_Command:mask=NSEventModifierFlagCommand;break;
        case kVK_RightShift:mask=NSEventModifierFlagShift|NX_DEVICERSHIFTKEYMASK;break;
        case kVK_RightControl:mask=NSEventModifierFlagControl|NX_DEVICERCTLKEYMASK;break;
        case kVK_RightOption:mask=NSEventModifierFlagOption|NX_DEVICERALTKEYMASK;break;
        case kVK_RightCommand:mask=NSEventModifierFlagCommand|NX_DEVICERCMDKEYMASK;break;
        default:return NO;
    }
    *action=(flags&mask)==mask?GHOSTTY_ACTION_PRESS:GHOSTTY_ACTION_RELEASE;
    return YES;
}
static BOOL wbReplayAfterCommit(NSEvent *event) {
    switch(event.keyCode){
        case kVK_UpArrow:case kVK_DownArrow:case kVK_RightArrow:return YES;
        case kVK_LeftArrow:return (mods(event)&(GHOSTTY_MODS_SHIFT|GHOSTTY_MODS_CTRL|GHOSTTY_MODS_ALT|GHOSTTY_MODS_SUPER))!=0;
        default:return NO;
    }
}
static BOOL wbControlText(NSString *s) {
    return s.length==1 && [s characterAtIndex:0]<0x20;
}
static NSString *wbKeyText(NSString *s) {
    if(!s.length)return nil;
    unichar c=[s characterAtIndex:0];
    return (c<32 || c==127 || (s.length==1 && c>=0xf700 && c<=0xf8ff))?nil:s;
}
static NSString *wbEventText(NSEvent *event) {
    NSString *s=event.characters;
    if(wbControlText(s))
        s=[event charactersByApplyingModifiers:event.modifierFlags & ~NSEventModifierFlagControl];
    return wbKeyText(s);
}
typedef void (^WBTerminalKeySink)(ghostty_input_key_s);
// The strings backing each key's text live only for this synchronous call.
static void wbSendTranslated(NSEvent *event,NSEvent *translated,BOOL wasMarked,BOOL marked,
                             NSArray<NSString *> *commits,WBTerminalKeySink send) {
    ghostty_input_action_e action=event.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS;
    BOOL composing=wasMarked||marked;
    if(commits.count){
        BOOL sent=NO;
        for(NSString *s in commits){
            if(!s.length || (composing && wbControlText(s)))continue;
            if(wasMarked){
                // Do not replay the physical selection key, especially Return.
                send((ghostty_input_key_s){.action=action,.text=s.UTF8String});
                sent=YES;
            }else{
                ghostty_input_key_s key=wbTerminalKeyEvent(event,translated,action);
                key.text=wbKeyText(s).UTF8String;
                send(key);
            }
        }
        if(sent && wbReplayAfterCommit(translated))send(wbTerminalKeyEvent(event,translated,action));
        return;
    }
    if(composing && wbControlText(event.characters))return;
    ghostty_input_key_s key=wbTerminalKeyEvent(event,translated,action);
    key.composing=composing;
    NSString *text=wbEventText(translated);
    key.text=text.UTF8String;
    send(key);
}
