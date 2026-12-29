extern int32_t wb_script_key_name(const char *,bool);
static id wbScriptError(NSScriptCommand *cmd,NSInteger code,NSString *reason){
    cmd.scriptErrorNumber=code;
    cmd.scriptErrorString=reason;
    return nil;
}
static WBTerminal *wbScriptView(NSScriptCommand *cmd,id item){
    if(!wbScriptValidate(cmd))return nil;
    if(![item isKindOfClass:WBScriptTerminal.class])return wbScriptError(cmd,errAEParamMissed,@"Missing terminal target.");
    WBTerminal *v=[item live];
    if(!v)return wbScriptError(cmd,errAEEventFailed,@"Terminal surface is no longer available.");
    return v;
}
@implementation NSApplication (WBPerformAction)
-(id)handlePerformActionScriptCommand:(NSScriptCommand *)cmd{
    if(!wbScriptValidate(cmd))return nil;
    NSString *action=cmd.directParameter;
    if(![action isKindOfClass:NSString.class])return wbScriptError(cmd,errAEParamMissed,@"Missing action string.");
    WBTerminal *view=wbScriptView(cmd,cmd.evaluatedArguments[@"on"]);
    if(!view)return nil;
    return @(ghostty_surface_binding_action(view.surface,action.UTF8String,[action lengthOfBytesUsingEncoding:NSUTF8StringEncoding]));
}
@end

// Translate the physical key once. Dead-key state is local to this one event.
static NSString *wbScriptCharacter(UInt16 code,ghostty_input_mods_e mods){
    TISInputSourceRef source=TISCopyCurrentKeyboardLayoutInputSource();
    if(!source)return nil;
    CFDataRef data=TISGetInputSourceProperty(source,kTISPropertyUnicodeKeyLayoutData);
    NSString *result=nil;
    if(data){
        UInt32 state=0;UniChar buf[8];UniCharCount size=0;
        UInt32 flags=((mods&GHOSTTY_MODS_SHIFT?shiftKey:0)|(mods&GHOSTTY_MODS_ALT?optionKey:0)|(mods&GHOSTTY_MODS_SUPER?cmdKey:0))>>8;
        if(UCKeyTranslate((const UCKeyboardLayout *)CFDataGetBytePtr(data),code,kUCKeyActionDown,flags,LMGetKbdType(),kUCKeyTranslateNoDeadKeysMask,&state,8,&size,buf)==noErr &&
           size>0 && buf[0]>=32 && buf[0]!=127 && !(buf[0]>=0xf700 && buf[0]<=0xf8ff)){
            result=[NSString stringWithCharacters:buf length:size];
        }
    }
    CFRelease(source);
    return result;
}
static uint32_t wbEnumCode(id arg){
    if([arg isKindOfClass:NSAppleEventDescriptor.class])return [arg enumCodeValue];
    return [arg isKindOfClass:NSNumber.class]?[arg unsignedIntValue]:0;
}
static BOOL wbValidateScriptParameters(NSScriptCommand *cmd,NSDictionary *args,id direct,uint32_t op){
    NSString *missing=nil;
    if(op=='InTx' && ![direct isKindOfClass:NSString.class])missing=@"Missing text to input.";
    if(op=='SMBt'){
        uint32_t code=wbEnumCode(direct);
        if(code!='GMlf' && code!='GMrt' && code!='GMmd')missing=@"Missing or unknown mouse button.";
    }
    if(op=='SMPs' || op=='SMSc'){
        if(![args[@"x"] isKindOfClass:NSNumber.class])missing=op=='SMPs'?@"Missing x position.":@"Missing x scroll delta.";
        else if(![args[@"y"] isKindOfClass:NSNumber.class])missing=op=='SMPs'?@"Missing y position.":@"Missing y scroll delta.";
    }
    if(!missing)return YES;
    wbScriptError(cmd,errAEParamMissed,missing);
    return NO;
}
static id wbInput(NSScriptCommand *cmd,WBTerminal *v,NSDictionary *args,id direct,uint32_t operation){
    if(v.locked)return wbScriptError(cmd,errAEEventNotPermitted,@"Terminal is read-only.");
    int code=0;
    if(operation=='SKey'){
        if(![direct isKindOfClass:NSString.class])return wbScriptError(cmd,errAEParamMissed,@"Missing key name.");
        code=wb_script_key_name([direct UTF8String],false);
        if(code<0)return wbScriptError(cmd,errAECoercionFail,[@"Unknown key name: " stringByAppendingString:direct]);
    }
    NSString *names=args[@"modifiers"] ?: @"";
    int flags=[names isKindOfClass:NSString.class]?wb_script_key_name(names.UTF8String,true):-1;
    if(flags<0)return wbScriptError(cmd,errAECoercionFail,[NSString stringWithFormat:@"Unknown modifier in: %@",names]);
    BOOL up=wbEnumCode(args[@"action"])=='GIrl';
    switch(operation){
        case 'InTx':{
            if(![direct isKindOfClass:NSString.class])return wbScriptError(cmd,errAEParamMissed,@"Missing text.");
            ghostty_surface_text(v.surface,[direct UTF8String],[direct lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
            break;
        }
        case 'SKey':{
            ghostty_input_mods_e translation=ghostty_surface_key_translation_mods(v.surface,flags);
            NSString *text=up?nil:wbScriptCharacter(code,translation);
            NSString *base=wbScriptCharacter(code,0);
            ghostty_input_key_s key={
                .keycode=code,.mods=flags,.action=up?GHOSTTY_ACTION_RELEASE:(wbEnumCode(args[@"action"])=='GIrr'?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS),
                .consumed_mods=translation&~(GHOSTTY_MODS_CTRL|GHOSTTY_MODS_SUPER),
                .unshifted_codepoint=base.length?[base characterAtIndex:0]:0,.text=text.UTF8String
            };
            ghostty_surface_key(v.surface,key);
            break;
        }
        case 'SMBt':{
            ghostty_input_mouse_button_e button;
            if(!cmd && [direct integerValue]>=GHOSTTY_MOUSE_LEFT && [direct integerValue]<=GHOSTTY_MOUSE_ELEVEN)button=[direct intValue];
            else switch(wbEnumCode(direct)){
                case 'GMlf':button=GHOSTTY_MOUSE_LEFT;break;
                case 'GMrt':button=GHOSTTY_MOUSE_RIGHT;break;
                case 'GMmd':button=GHOSTTY_MOUSE_MIDDLE;break;
                default:return wbScriptError(cmd,errAEWrongDataType,@"Unknown mouse button.");
            }
            ghostty_surface_mouse_button(v.surface,up?GHOSTTY_MOUSE_RELEASE:GHOSTTY_MOUSE_PRESS,button,flags);
            break;
        }
        case 'SMPs':
        case 'SMSc':{
            NSNumber *x=args[@"x"],*y=args[@"y"];
            if(![x isKindOfClass:NSNumber.class]||![y isKindOfClass:NSNumber.class]||!isfinite(x.doubleValue)||!isfinite(y.doubleValue))
                return wbScriptError(cmd,errAECoercionFail,@"Expected finite x and y coordinates.");
            if(operation=='SMPs'){
                ghostty_surface_mouse_pos(v.surface,x.doubleValue,y.doubleValue,flags);
            }else{
                int phase=GHOSTTY_MOUSE_MOMENTUM_NONE;
                switch(wbEnumCode(args[@"momentum"])){
                    case 'SMbg':phase=GHOSTTY_MOUSE_MOMENTUM_BEGAN;break;
                    case 'SMst':phase=GHOSTTY_MOUSE_MOMENTUM_STATIONARY;break;
                    case 'SMch':phase=GHOSTTY_MOUSE_MOMENTUM_CHANGED;break;
                    case 'SMen':phase=GHOSTTY_MOUSE_MOMENTUM_ENDED;break;
                    case 'SMcn':phase=GHOSTTY_MOUSE_MOMENTUM_CANCELLED;break;
                    case 'SMmb':phase=GHOSTTY_MOUSE_MOMENTUM_MAY_BEGIN;break;
                }
                ghostty_surface_mouse_scroll(v.surface,x.doubleValue,y.doubleValue,(phase<<1)|[args[@"precision"] boolValue]);
            }
            break;
        }
        default:return wbScriptError(cmd,errAEEventNotHandled,@"Unknown input command.");
    }
    return @YES;
}
@interface WBInputScriptCommand : NSScriptCommand
@end
@implementation WBInputScriptCommand
-(id)performDefaultImplementation{
    if(!wbScriptValidate(self))return nil;
    NSDictionary *args=self.evaluatedArguments;
    if(!wbValidateScriptParameters(self,args,self.directParameter,self.commandDescription.appleEventCode))return nil;
    WBTerminal *v=wbScriptView(self,args[@"terminal"]);
    if(!v)return nil;
    wbInput(self,v,args,self.directParameter,self.commandDescription.appleEventCode);
    return nil;
}
@end
#ifdef WB_FIXTURES
static BOOL wbScriptTestInput(WBScriptTerminal *item,BOOL enabled){
    NSScriptSuiteRegistry *reg=NSScriptSuiteRegistry.sharedScriptSuiteRegistry;
    for(NSArray *example in @[
        @[@((uint32_t)'InTx'),@"脚本输入",@{}],
        @[@((uint32_t)'SKey'),@"enter",@{}],
        @[@((uint32_t)'SKey'),@"enter",@{@"action":@((uint32_t)'GIrl')}],
        @[@((uint32_t)'SMPs'),NSNull.null,@{@"x":@13,@"y":@20}],
        @[@((uint32_t)'SMBt'),@((uint32_t)'GMlf'),@{}],
        @[@((uint32_t)'SMBt'),@((uint32_t)'GMlf'),@{@"action":@((uint32_t)'GIrl')}],
        @[@((uint32_t)'SMSc'),NSNull.null,@{@"x":@0,@"y":@0,@"momentum":@((uint32_t)'SMen')}],
    ]){
        FourCharCode code=[example[0] unsignedIntValue];
        NSScriptCommandDescription *desc=[reg commandDescriptionWithAppleEventClass:'Ghst' andAppleEventCode:code];
        NSScriptCommand *cmd=[desc createCommandInstance];
        if(![cmd isKindOfClass:WBInputScriptCommand.class])return NO;
        NSMutableDictionary *args=[example[2] mutableCopy];
        args[@"terminal"]=item;
        cmd.arguments=args;
        if(example[1]!=NSNull.null)cmd.directParameter=example[1];
        [cmd performDefaultImplementation];
        if(cmd.scriptErrorNumber!=(enabled?0:errAEEventNotPermitted)){
            fprintf(stderr,"Script input code=%u error=%ld\n",code,(long)cmd.scriptErrorNumber);
            return NO;
        }
    }
    if(enabled){
        // Invalid parameter cases must fail before reaching the surface.
        for(NSArray *bad in @[
            @[@((uint32_t)'InTx'),NSNull.null,@{},@(errAEParamMissed),@"Missing text to input."],
            @[@((uint32_t)'SKey'),NSNull.null,@{},@(errAEParamMissed),@"Missing key name."],
            @[@((uint32_t)'SKey'),@"invalid-key",@{},@(errAECoercionFail),@"Unknown key name: invalid-key"],
            @[@((uint32_t)'SKey'),@"enter",@{@"modifiers":@"invalid"},@(errAECoercionFail),@"Unknown modifier in: invalid"],
            @[@((uint32_t)'SMBt'),@9,@{},@(errAEParamMissed),@"Missing or unknown mouse button."],
            @[@((uint32_t)'SMPs'),NSNull.null,@{@"y":@0},@(errAEParamMissed),@"Missing x position."],
            @[@((uint32_t)'SMSc'),NSNull.null,@{@"x":@0},@(errAEParamMissed),@"Missing y scroll delta."],
        ]){
            NSScriptCommandDescription *desc=[reg commandDescriptionWithAppleEventClass:'Ghst' andAppleEventCode:[bad[0] unsignedIntValue]];
            NSScriptCommand *cmd=[desc createCommandInstance];
            NSMutableDictionary *args=[bad[2] mutableCopy];
            args[@"terminal"]=item;
            cmd.arguments=args;
            if(bad[1]!=NSNull.null)cmd.directParameter=bad[1];
            [cmd performDefaultImplementation];
            if(cmd.scriptErrorNumber!=[bad[3] integerValue] || ![cmd.scriptErrorString isEqual:bad[4]]){
                fprintf(stderr,"Script input error mismatch expected=%s actual=%ld\n",
                    [bad[4] UTF8String],(long)cmd.scriptErrorNumber);
                return NO;
            }
        }
        fprintf(stderr,"Script input argument_errors=7\n");
    }
    fprintf(stderr,"Script input enabled=%d validated=1\n",enabled);
    return YES;
}
#endif
