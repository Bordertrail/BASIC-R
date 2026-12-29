// NSScriptCommand stays on the main thread while GPUI opens or updates a window.
#import "Shortcuts.h"
static BOOL wbIntentAllowed(BOOL prompt);
static WBTerminal *wbIntentLive(WBScriptTerminal *target);
static NSDictionary *wbIntentRow(WBScriptTerminal *target);
@interface WBWindowRequest : NSObject
@property(nonatomic,strong) NSScriptCommand *command;
@property(nonatomic,copy) void (^localReply)(id);
@property(nonatomic) NSTimeInterval deadline;
@property(nonatomic,copy) WBIntentReply reply;
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,strong) WBScriptTerminal *terminal;
@property(nonatomic,copy) NSDictionary *configuration;
@property(nonatomic) uint32_t operation,direction;
@property(nonatomic) BOOL targeted,newQuick;
@end
@implementation WBWindowRequest
@end
static BOOL wbScriptString(id value){
    return [value isKindOfClass:NSString.class] && [value UTF8String] && [value lengthOfBytesUsingEncoding:NSUTF8StringEncoding]==strlen([value UTF8String]);
}
static NSDictionary *wbParseConfiguration(NSScriptCommand *cmd,NSDictionary *raw){
    if(![raw isKindOfClass:NSDictionary.class])return wbScriptError(cmd,errAECoercionFail,@"configuration must be a surface configuration record.");
    for(id key in raw)if(![key isKindOfClass:NSString.class])return wbScriptError(cmd,errAECoercionFail,@"configuration must be a surface configuration record.");
    NSMutableDictionary *result=[@{@"fontSize":@0,@"workingDirectory":@"",@"command":@"",@"initialInput":@"",@"waitAfterCommand":@NO,@"environmentVariables":@[]} mutableCopy];
    for(NSString *key in result.allKeys){
        id value=raw[key];
        if(!value)continue;
        if([key isEqual:@"fontSize"]){
            if(![value isKindOfClass:NSNumber.class])return wbScriptError(cmd,errAECoercionFail,@"font size must be a number.");
            if(!isfinite([value floatValue]))return wbScriptError(cmd,errAECoercionFail,@"font size must be a finite number.");
            if([value doubleValue]<0)return wbScriptError(cmd,errAECoercionFail,@"font size must be a positive number.");
            value=@([value floatValue]);
        }else if([key isEqual:@"waitAfterCommand"]){
            if(![value isKindOfClass:NSNumber.class])return wbScriptError(cmd,errAECoercionFail,@"wait after command must be boolean.");
            value=@([value boolValue]);
        }else if([key isEqual:@"environmentVariables"]){
            if(![value isKindOfClass:NSArray.class])return wbScriptError(cmd,errAECoercionFail,@"environment variables must be a list of text.");
            NSMutableDictionary *assignments=[NSMutableDictionary dictionary];
            for(NSString *entry in value){
                if(!wbScriptString(entry) || ![entry containsString:@"="])
                    return wbScriptError(cmd,errAECoercionFail,@"environment variables expected KEY=VALUE.");
                assignments[[entry substringToIndex:[entry rangeOfString:@"="].location]]=entry;
            }
            value=assignments.allValues;
        }else if(!wbScriptString(value)){
            NSString *name=@{@"workingDirectory":@"initial working directory",@"initialInput":@"initial input"}[key] ?: key;
            return wbScriptError(cmd,errAECoercionFail,[name stringByAppendingString:@" must be text."]);
        }
        result[key]=[value copy];
    }
    return result;
}
static NSDictionary *wbConfiguration(NSScriptCommand *cmd){
    return wbParseConfiguration(cmd,cmd.evaluatedArguments[@"configuration"] ?: @{});
}
static bool wbApplyConfiguration(void *request,ghostty_surface_config_s *cfg){
    NSDictionary *config=[(__bridge WBWindowRequest *)request configuration];
    NSString *input=config[@"initialInput"],*command=config[@"command"];
    cfg->font_size=[config[@"fontSize"] floatValue];
    cfg->wait_after_command=[config[@"waitAfterCommand"] boolValue];
    if(input.length)cfg->initial_input=input.UTF8String;
#ifdef WB_FIXTURES
    if(testing && input.length && !command.length)cfg->command="/bin/zsh -f";
#endif
    if(command.length)cfg->command=command.UTF8String;
    NSArray *entries=config[@"environmentVariables"];
    if(entries.count){
        cfg->env_vars=calloc(entries.count,sizeof(ghostty_env_var_s));
        if(!cfg->env_vars)return false;
        for(NSString *entry in entries){
            NSUInteger split=[entry rangeOfString:@"="].location;
            cfg->env_vars[cfg->env_var_count++]=(ghostty_env_var_s){
                .key=[entry substringToIndex:split].UTF8String,.value=[entry substringFromIndex:split+1].UTF8String};
        }
    }
    return true;
}
static bool (*wbEnqueue)(void *);
void wb_script_install(bool (*send)(void *)){
    wbEnqueue=send;
    [NSScriptSuiteRegistry sharedScriptSuiteRegistry];
}
static BOOL wbEnqueueCommand(NSScriptCommand *cmd,NSWindow *(^resolve)(void),WBScriptTerminal *terminal,BOOL targeted,void (^localReply)(id)){
    if(!wbScriptValidate(cmd))return NO;
    NSWindow *window=resolve?resolve():nil;
    if((targeted && !window) || (terminal && !terminal.live)){
        wbScriptError(cmd,errAEEventFailed,terminal?@"Terminal surface is no longer available.":@"Target window is no longer available.");
        return NO;
    }
    uint32_t operation=cmd.commandDescription.appleEventCode;
    uint32_t direction=wbEnumCode(cmd.evaluatedArguments[@"direction"]);
    if(operation=='Splt' && direction!='GSrt' && direction!='GSlf' && direction!='GSup' && direction!='GSdn'){
        wbScriptError(cmd,errAEParamMissed,@"Missing or unknown split direction.");
        return NO;
    }
    WBWindowRequest *req=[WBWindowRequest new];
    if(localReply)req.deadline=NSProcessInfo.processInfo.systemUptime+4;
    req.configuration=wbConfiguration(cmd);
    if(!req.configuration)return NO;
    req.operation=operation;
    req.direction=direction;
    req.window=window;req.targeted=targeted||window!=nil;req.terminal=terminal;req.command=cmd;req.localReply=localReply;
    if(!wbEnqueue || !wbEnqueue((__bridge void *)req)){wbScriptError(cmd,errAEEventFailed,@"Workbench is busy.");return NO;}
    CFRetain((__bridge CFTypeRef)req);
    return YES;
}
static id wbQueueCommand(NSScriptCommand *cmd,NSWindow *(^resolve)(void),WBScriptTerminal *terminal,BOOL targeted){
    // Same-process Apple events can execute on the sender's worker thread.
    // Complete those synchronously there, keeping the GPUI thread free.
    if(!NSThread.isMainThread){
        dispatch_semaphore_t ready=dispatch_semaphore_create(0);
        __block id result=nil;
        __block BOOL queued=NO;
        dispatch_sync(dispatch_get_main_queue(),^{
            queued=wbEnqueueCommand(cmd,resolve,terminal,targeted,^(id value){
                result=value;
                dispatch_semaphore_signal(ready);
            });
        });
        if(!queued)return nil;
        if(dispatch_semaphore_wait(ready,dispatch_time(DISPATCH_TIME_NOW,4*NSEC_PER_SEC)))
            return wbScriptError(cmd,errAETimeout,@"The window did not respond.");
        return result;
    }
    if(wbEnqueueCommand(cmd,resolve,terminal,targeted,nil)) [cmd suspendExecution];
    return nil;
}
@implementation NSApplication (WBScriptCommands)
-(id)handleNewSurfaceConfigurationScriptCommand:(NSScriptCommand *)cmd{return wbScriptValidate(cmd)?wbConfiguration(cmd):nil;}
-(id)handleNewWindowScriptCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,nil,nil,NO);}
-(id)handleNewTabScriptCommand:(NSScriptCommand *)cmd{
    if(!wbScriptValidate(cmd))return nil;
    WBScriptWindow *group=cmd.evaluatedArguments[@"window"];
    if(group && ![group isKindOfClass:WBScriptWindow.class])return wbScriptError(cmd,errAEWrongDataType,@"Expected a window.");
    if(!group && cmd.arguments[@"window"])return wbScriptError(cmd,errAEEventFailed,@"Target window is no longer available.");
    if(group)return wbQueueCommand(cmd,^NSWindow *{return group.selectedTab.window;},nil,YES);
    return wbQueueCommand(cmd,^NSWindow *{return wbPreferredTerminalWindow();},nil,NO);
}
-(id)handleQuitScriptCommand:(NSScriptCommand *)cmd{
    if(wbScriptValidate(cmd))[self terminate:nil];
    return nil;
}
@end
@implementation WBScriptWindow (WBCommands)
-(id)handleCloseWindowCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,^NSWindow *{return self.selectedTab.window;},nil,YES);}
@end
@implementation WBScriptTab (WBCommands)
-(id)handleCloseTabCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,^NSWindow *{return self.window;},nil,YES);}
@end
@implementation WBScriptTerminal (WBCommands)
-(id)handleFocusCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,^NSWindow *{return self.live.window;},self,YES);}
-(id)handleCloseCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,^NSWindow *{return self.live.window;},self,YES);}
-(id)handleSplitCommand:(NSScriptCommand *)cmd{return wbQueueCommand(cmd,^NSWindow *{return self.live.window;},self,YES);}
@end
static BOOL wbRequestExpired(WBWindowRequest *request){
    return request.deadline>0 && NSProcessInfo.processInfo.systemUptime>=request.deadline;
}
// A window can outlive a closed, parked or transferred child. Never
// downgrade a request addressed to a terminal to a window-only request.
static WBTerminal *wbRequestLeaf(WBWindowRequest *request){
    WBTerminal *view=request.reply?wbIntentLive(request.terminal):request.terminal.live;
    return view && view.window==request.window?view:nil;
}
static BOOL wbRequestTargetIsLive(WBWindowRequest *request){
    if(!request.targeted)return YES;
    return request.window && (!request.terminal || wbRequestLeaf(request));
}
uint32_t wb_request_info(void *ptr,uint32_t *direction,const char **directory,bool *targeted){
    WBWindowRequest *req=(__bridge WBWindowRequest *)ptr;
    if(!req || wbRequestExpired(req))return 0;
    *direction=req.direction;
    *directory=[req.configuration[@"workingDirectory"] UTF8String];
    *targeted=req.targeted;
    return (req.reply?wbIntentAllowed(NO):wbScriptEnabled()) && wbRequestTargetIsLive(req) ? req.operation : 0;
}
bool wb_request_matches(void *ptr,void *host,void *pane){
    WBWindowRequest *req=(__bridge WBWindowRequest *)ptr;
    if(!req || wbRequestExpired(req) || !(req.reply?wbIntentAllowed(NO):wbScriptEnabled()) ||
        !req.window || req.window!=[(__bridge NSView *)host window])return false;
    if(!req.terminal)return pane==NULL;
    WBTerminal *view=wbRequestLeaf(req);
    return view && (!pane || view==(__bridge WBTerminal *)pane);
}
void wb_request_finish(void *ptr,bool ok,void *host,void *pane){
    WBWindowRequest *req=CFBridgingRelease(ptr);
    if(req.reply){
        if(!wbIntentAllowed(NO)){req.reply(nil,WBIntentStatusPermissionDenied);return;}
        if(!ok){req.reply(nil,wbRequestTargetIsLive(req)?WBIntentStatusFailed:WBIntentStatusSurfaceNotFound);return;}
        if(req.operation=='Clos'||req.operation=='Fcus'){req.reply(@[],WBIntentStatusSuccess);return;}
        WBScriptTab *tab=wbTab([(__bridge NSView *)host window]);
        if(req.operation=='NTab' && req.targeted && req.window!=wbQuick && ![req.window.tabbedWindows containsObject:tab.window]){req.reply(nil,WBIntentStatusSurfaceNotFound);return;}
        WBScriptTerminal *leaf=pane?wbLeaf((__bridge WBTerminal *)pane):tab.current;
        NSMutableArray *rows=[NSMutableArray array];
        for(WBScriptTerminal *item in req.operation=='Quik'?tab.members:(leaf?@[leaf]:@[])){
            NSDictionary *row=wbIntentRow(item);
            if(row && req.newQuick){
                NSMutableDictionary *created=[row mutableCopy];
                created[@"newQuick"]=@"1";
                row=created;
            }
            if(row)[rows addObject:row];
        }
        req.reply(rows.count?rows:nil,rows.count?WBIntentStatusSuccess:WBIntentStatusSurfaceNotFound);
        return;
    }
    if(wbRequestExpired(req))return;
    NSScriptCommand *cmd=req.command;
    id result=nil;
    if(wbScriptValidate(cmd)){
        WBScriptTab *tab=wbTab([(__bridge NSView *)host window]);
        if(ok)switch(req.operation){
            case 'NWin': result=wbGroupWindow(tab);ok=result!=nil;break;
            case 'NTab': result=tab;ok=tab && (!req.targeted || (req.window && req.window==wbQuick) || [wbGroup(req.window) containsObject:tab]);break;
            case 'Splt': result=wbLeaf((__bridge WBTerminal *)pane);ok=[result live]!=nil;break;
        }
        if(!ok)wbScriptError(cmd,errAEEventFailed,@"Unable to apply command to the requested target.");
    }
    if(req.localReply)req.localReply(ok?result:nil);
    else [cmd resumeExecutionWithResult:ok?result:nil];
}
#ifdef WB_FIXTURES
// Exercise the real suite registry and GPUI queue without sending Apple events
// to any other app. Substitute only the Apple event reply transport.
@interface WBFixtureReply : NSScriptCommand
@property(nonatomic) BOOL waiting;
@property(nonatomic,strong) id result;
@end
@implementation WBFixtureReply
-(void)suspendExecution{self.waiting=YES;}
-(void)resumeExecutionWithResult:(id)result{self.result=result;self.waiting=NO;}
@end
static WBFixtureReply *wbExample(uint32_t code,NSDictionary *args){
    NSScriptCommandDescription *desc=[NSScriptSuiteRegistry.sharedScriptSuiteRegistry commandDescriptionWithAppleEventClass:'Ghst' andAppleEventCode:code];
    WBFixtureReply *cmd=[[WBFixtureReply alloc] initWithCommandDescription:desc];
    cmd.arguments=args;
    return cmd;
}
static int wbRoundTrip;
static NSTask *wbSender;
static NSAppleEventDescriptor *wbSelfEvent(pid_t pid,uint32_t code,NSAppleEventDescriptor *target){
    NSAppleEventDescriptor *event=[NSAppleEventDescriptor appleEventWithEventClass:'Ghst' eventID:code
        targetDescriptor:[NSAppleEventDescriptor descriptorWithProcessIdentifier:pid] returnID:kAutoGenerateReturnID transactionID:kAnyTransactionID];
    if(target)[event setParamDescriptor:target forKeyword:keyDirectObject];
    NSError *error=nil;
    NSAppleEventDescriptor *reply=[event sendEventWithOptions:NSAppleEventSendWaitForReply|NSAppleEventSendNeverInteract timeout:5 error:&error];
    NSInteger status=[reply paramDescriptorForKeyword:keyErrorNumber].int32Value;
    fprintf(stderr,"Self AppleEvent code=%u status=%zd error=%zd result=%u\n",code,status,error.code,[reply paramDescriptorForKeyword:keyDirectObject].descriptorType);
    fprintf(stderr,"Self descriptor %s\n",reply.description.UTF8String);
    if(status)fprintf(stderr,"Self response %s\n",[reply paramDescriptorForKeyword:keyErrorString].stringValue.UTF8String);
    return status || error?nil:reply;
}
// The child targets only the verified test parent. Send the identical action
// to the released split and to a surviving pane, using their public IDs.
static bool wbCheckScriptTarget(pid_t pid,NSString *identifier,BOOL live){
    if(!identifier.length || pid!=getppid())return false;
    NSAppleEventDescriptor *record=[NSAppleEventDescriptor recordDescriptor];
    [record setDescriptor:[NSAppleEventDescriptor descriptorWithTypeCode:'Gtrm'] forKeyword:keyAEDesiredClass];
    [record setDescriptor:[NSAppleEventDescriptor descriptorWithEnumCode:formUniqueID] forKeyword:keyAEKeyForm];
    [record setDescriptor:[NSAppleEventDescriptor descriptorWithString:identifier] forKeyword:keyAEKeyData];
    [record setDescriptor:NSAppleEventDescriptor.nullDescriptor forKeyword:keyAEContainer];
    NSAppleEventDescriptor *object=[record coerceToDescriptorType:typeObjectSpecifier];
    if(!object)return false;
    NSAppleEventDescriptor *event=[NSAppleEventDescriptor appleEventWithEventClass:'Ghst' eventID:'PfAc'
        targetDescriptor:[NSAppleEventDescriptor descriptorWithProcessIdentifier:pid]
        returnID:kAutoGenerateReturnID transactionID:kAnyTransactionID];
    [event setParamDescriptor:object forKeyword:'GonT'];
    [event setParamDescriptor:[NSAppleEventDescriptor descriptorWithString:@"reset_font_size"] forKeyword:keyDirectObject];
    NSError *error=nil;
    NSAppleEventDescriptor *reply=[event sendEventWithOptions:NSAppleEventSendWaitForReply|NSAppleEventSendNeverInteract timeout:3 error:&error];
    NSInteger status=[reply paramDescriptorForKeyword:keyErrorNumber].int32Value;
    BOOL performed=[reply paramDescriptorForKeyword:keyDirectObject].booleanValue;
    fprintf(stderr,"Script child live=%d performed=%d status=%zd transport=%zd\n",live,performed,status,error.code);
    if(!reply || error)return false;
    return live ? (performed && status==0) :
        (!performed && (status==errAENoSuchObject || status==errAEParamMissed || status==errAEEventFailed));
}
bool wb_script_sender(void){
    @autoreleasepool{
        char own[PROC_PIDPATHINFO_MAXSIZE],parent[PROC_PIDPATHINFO_MAXSIZE];
        fprintf(stderr,"Starting script sender\n");
        pid_t pid=getppid();
        if(pid<=1 || proc_pidpath(getpid(),own,sizeof own)<=0 || proc_pidpath(pid,parent,sizeof parent)<=0 ||
           strcmp(own,parent)!=0 || getppid()!=pid)return false;
        fprintf(stderr,"Sender verified\n");
        NSDictionary *env=NSProcessInfo.processInfo.environment;
        if(!wbCheckScriptTarget(pid,env[@"WB_CLOSED_ID"],NO) ||
           !wbCheckScriptTarget(pid,env[@"WB_LIVE_ID"],YES))return false;
        NSAppleEventDescriptor *reply=wbSelfEvent(pid,'NWin',nil);
        NSAppleEventDescriptor *target=[reply paramDescriptorForKeyword:keyDirectObject];
        return target.descriptorType==typeObjectSpecifier && getppid()==pid && wbSelfEvent(pid,'ClWn',target)!=nil;
    }
}
static void wbCheckRoundTrip(NSString *closed,NSString *live){
    if(getenv("WB_LOCAL_EVENT_TEST")){
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
            @autoreleasepool {
                NSAppleEventDescriptor *reply=wbSelfEvent(getpid(),'NWin',nil);
                NSAppleEventDescriptor *target=[reply paramDescriptorForKeyword:keyDirectObject];
                BOOL ok=target.descriptorType==typeObjectSpecifier && wbSelfEvent(getpid(),'ClWn',target)!=nil;
                dispatch_async(dispatch_get_main_queue(),^{wbRoundTrip=ok?1:-1;});
            }
        });
        return;
    }
    NSTask *task=[NSTask new];wbSender=task;
    task.executableURL=NSBundle.mainBundle.executableURL;
    task.arguments=@[@"--script-sender"];
    NSMutableDictionary *env=[NSProcessInfo.processInfo.environment mutableCopy];
    env[@"WB_CLOSED_ID"]=closed;
    env[@"WB_LIVE_ID"]=live;
    task.environment=env;
    task.terminationHandler=^(NSTask *done){
        int status=done.terminationStatus;fprintf(stderr,"Sender exited %d\n",status);
        dispatch_async(dispatch_get_main_queue(),^{wbRoundTrip=status==0?1:-1;});
    };
    NSError *error=nil;
    if(![task launchAndReturnError:&error]){wbRoundTrip=-1;fprintf(stderr,"Sender launch error %zd\n",error.code);}
}
bool wb_fixture_script_windows(void *ptr,uint32_t n){
    if(!testing)return false;
    static WBFixtureReply *cmd;
    static WBScriptWindow *window;
    static WBScriptTab *tab;
    static WBScriptTerminal *original,*second;
    static NSString *closedID;
    WBTerminal *root=(__bridge WBTerminal *)ptr;
    if(cmd.waiting || cmd.scriptErrorNumber){
        fprintf(stderr,"Script command waiting=%d error=%zd\n",cmd.waiting,cmd.scriptErrorNumber);
        return false;
    }
    switch(n){
        case 1:{
            NSDictionary *config=@{@"workingDirectory":root.startingDirectory,@"fontSize":@14,@"waitAfterCommand":@YES,
                @"environmentVariables":@[@"WB_FIXTURE=old",@"WB_FIXTURE=value=42"],@"command":@"/bin/sh -c 'echo \"$WB_FIXTURE\"; exec /bin/cat'",@"initialInput":@"初始中文\n"};
            WBFixtureReply *bad=wbExample('NSCf',@{@"configuration":@{@"environmentVariables":@[@"BAD"]}});
            if([NSApp handleNewSurfaceConfigurationScriptCommand:bad] || bad.scriptErrorNumber!=errAECoercionFail)return false;
            for(NSDictionary *invalid in @[
                @{@"fontSize":@(-1)},@{@"fontSize":@"large"},@{@"fontSize":@(INFINITY)},
                @{@"workingDirectory":@1},@{@"waitAfterCommand":@"no"},
                @{@"initialInput":@2},@{@"command":@[]}
            ]){
                WBFixtureReply *request=wbExample('NSCf',@{@"configuration":invalid});
                if([NSApp handleNewSurfaceConfigurationScriptCommand:request] ||
                   request.scriptErrorNumber!=errAECoercionFail || !request.scriptErrorString.length)return false;
            }
            fprintf(stderr,"Script configuration argument_errors=8\n");
            NSDictionary *copy=[NSApp handleNewSurfaceConfigurationScriptCommand:wbExample('NSCf',@{@"configuration":config})];
            if([copy[@"environmentVariables"] count]!=1 || ![copy[@"initialInput"] isEqual:@"初始中文\n"])return false;
            cmd=wbExample('NWin',@{@"configuration":copy});
            [NSApp handleNewWindowScriptCommand:cmd];break;
        }
        case 2:{
            window=cmd.result;
            if(![window isKindOfClass:WBScriptWindow.class] || window.tabs.count!=1 || window.primary.window==root.window)return false;
            WBTerminal *v=window.selectedTab.focusedTerminal.live;
            if(!wb_probe((__bridge void *)v,"value=42","forbidden",false) || !wb_probe((__bridge void *)v,"初始中文","forbidden",false))return false;
            cmd=wbExample('NTab',@{@"window":window});
            [NSApp handleNewTabScriptCommand:cmd];break;
        }
        case 3:{
            tab=cmd.result;
            if(![tab isKindOfClass:WBScriptTab.class] || ![window.tabs containsObject:tab] || window.tabs.count!=2)return false;
            original=tab.focusedTerminal;
            WBScriptWindow *first=wbGroupWindow(window.tabs.firstObject),*last=wbGroupWindow(window.tabs.lastObject);
            if(![first.scriptID hasPrefix:@"tab-group-"] || ![first.scriptID isEqual:last.scriptID] ||
               ![tab.scriptID hasPrefix:@"tab-"] || [first.scriptID isEqual:tab.scriptID] ||
               [first.scriptID isEqual:[[window.tabs firstObject] scriptID]] ||
               ![NSApp valueInWbScriptWindowsWithUniqueID:first.scriptID])return false;
            WBFixtureReply *badDirection=wbExample('Splt',@{@"direction":@0});
            [original handleSplitCommand:badDirection];
            if(badDirection.waiting || badDirection.scriptErrorNumber!=errAEParamMissed)return false;
            fprintf(stderr,"Script window group_id=true tab_id=true bad_direction=true\n");
            if(!wb_probe((__bridge void *)original.live,"","value=42",false))return false;
            cmd=wbExample('Splt',@{@"direction":@((uint32_t)'GSrt')});
            [original handleSplitCommand:cmd];break;
        }
        case 4:{
            second=cmd.result;
            if(![second isKindOfClass:WBScriptTerminal.class] || second==original || tab.terminals.count!=2 || tab.focusedTerminal!=second)return false;
            cmd=wbExample('Fcus',@{});
            [original handleFocusCommand:cmd];break;
        }
        case 5:{
            if(tab.focusedTerminal!=original)return false;
            cmd=wbExample('Clos',@{});
            closedID=second.scriptID;
            [second handleCloseCommand:cmd];break;
        }
        case 6:{
            if(second.live || tab.terminals.count!=1 || tab.focusedTerminal!=original)return false;
            WBFixtureReply *stale=wbExample('Fcus',@{});
            [second handleFocusCommand:stale];
            if(stale.scriptErrorNumber!=errAEEventFailed)return false;
            cmd=wbExample('ClTb',@{});
            [tab handleCloseTabCommand:cmd];break;
        }
        case 7:{
            if(window.tabs.count!=1 || original.live)return false;
            cmd=wbExample('ClWn',@{});
            [window handleCloseWindowCommand:cmd];break;
        }
        case 8:
            if(NSApp.wbScriptWindows.count!=1 || NSApp.wbFrontWindow.primary.window!=root.window)return false;
            if(getenv("WB_EVENT_TEST"))wbCheckRoundTrip(closedID,wbLeaf(root).scriptID);
            return true;
        case 9:if(wbSender.running)[wbSender terminate];return wbRoundTrip==1 && NSApp.wbScriptWindows.count==1 && NSApp.wbFrontWindow.primary.window==root.window;
        default:return false;
    }
    return cmd && cmd.waiting;
}
#endif
