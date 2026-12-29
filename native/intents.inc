#import <CoreImage/CoreImage.h>
#import <IOSurface/IOSurface.h>

// A Shortcuts grant never enables AppleScript or vice versa. Resolve every
// AppEntity against Rust's currently published members, even after a prompt.
static BOOL wbIntentAllowed(BOOL prompt){
    const char *value=NULL,*key="macos-shortcuts";
    if(!wbBaseConfig||!ghostty_config_get(wbBaseConfig,&value,key,strlen(key))||!value)return NO;
    if(!strcmp(value,"allow"))return YES;
    if(strcmp(value,"ask")||testing)return NO;
    NSString *grant=@"dev.rustworkbench.app.shortcutsPermission";
    NSUserDefaults *prefs=NSUserDefaults.standardUserDefaults;
    if([prefs boolForKey:grant])return YES;
    static BOOL asking;
    if(!prompt||asking)return NO;
    asking=YES;
    NSAlert *alert=[NSAlert new];
    BOOL zh=[NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"];
    alert.messageText=zh?@"允许“快捷指令”与 BASIC-R 交互吗？":@"Allow Shortcuts to interact with BASIC-R?";
    alert.informativeText=zh?@"快捷指令可以读取终端内容、输入文本和运行命令。允许后会记住此选择。":@"Shortcuts can read terminal contents, type text, and run commands. Approval will be remembered.";
    [alert addButtonWithTitle:zh?@"允许":@"Allow"];
    [alert addButtonWithTitle:zh?@"不允许":@"Don’t Allow"];
    [alert.buttons.lastObject setKeyEquivalent:@"\033"];
    [NSApp activate];
    BOOL accepted=[alert runModal]==NSAlertFirstButtonReturn;
    asking=NO;
    if(accepted)[prefs setBool:YES forKey:grant];
    return accepted&&wbIntentAllowed(NO);
}
static WBTerminal *wbIntentLive(WBScriptTerminal *target){
    WBTerminal *v=target.view;
    return v.surface && !v.parked && !v.exited && [wbTab(v.window).members containsObject:target]?v:nil;
}
static WBScriptTerminal *wbIntentParentInWindow(NSWindow *window){
    if(!window || window==wbQuick)return nil;
    WBScriptTab *tab=wbTab(window);
    if(wbIntentLive(tab.current))return tab.current;
    for(WBScriptTerminal *item in tab.members)if(wbIntentLive(item))return item;
    return nil;
}
// The key window can be a sheet or a floating quick terminal. Follow the
// ordinary terminal which was main most recently, like preferredParent.
static WBScriptTerminal *wbIntentParent(void){
    WBScriptTerminal *target=wbIntentParentInWindow(wbPreferredTerminalWindow()) ?: wbIntentParentInWindow(wbLastTerminalMain);
    if(target)return target;
    for(NSWindow *window in NSApp.windows.reverseObjectEnumerator){
        target=wbIntentParentInWindow(window);
        if(target)return target;
    }
    return nil;
}
static WBScriptTerminal *wbIntentTarget(NSString *uid){
    if(!uid.length)return nil;
    for(NSWindow *window in NSApp.windows)for(WBScriptTerminal *item in wbTab(window).members){
        if([item.identifier isEqual:uid]&&wbIntentLive(item))return item;
    }
    return nil;
}
// AppEntity display images come only from this exact, currently authorized
// terminal. Reading the Metal layer excludes sibling splits and other windows.
NSData *wb_intent_thumbnail(NSString *identifier){
    if(!NSThread.isMainThread||!wbIntentAllowed(NO))return nil;
    WBTerminal *v=wbIntentLive(wbIntentTarget(identifier));
    CGImageRef cg=wbPaneImage(v,384,256);
    if(!cg)return nil;
    NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithCGImage:cg];
    CGImageRelease(cg);
    return [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

static NSDictionary *wbIntentRow(WBScriptTerminal *item){
    WBTerminal *v=wbIntentLive(item);
    if(!v)return nil;
    NSMutableString *cwd=[NSMutableString string];
    if(v.reportedDirectory.length)[cwd appendString:v.reportedDirectory];
    else wb_cwd((__bridge void *)v,(__bridge void *)cwd,wbScriptDirectory);
    ghostty_string_s tty=ghostty_surface_tty_name(v.surface);
    NSString *path=tty.ptr?[[NSString alloc] initWithBytes:tty.ptr length:tty.len encoding:NSUTF8StringEncoding]:nil;
    if(tty.ptr)ghostty_string_free(tty);
    return @{@"id":item.identifier,@"title":item.overrideTitle.length?item.overrideTitle:(item.program ?: @""),
        @"directory":cwd.length?cwd:(v.startingDirectory ?: @""),@"tty":path ?: @"",
        @"ready":v.reportedDirectory.length&&item.program.length&&v.layer.contents?@"1":@"0",
        @"pid":@(ghostty_surface_foreground_pid(v.surface)).stringValue,@"kind":v.window==wbQuick?@"quick":@"normal"};
}
static NSString *wbIntentText(WBTerminal *v,NSString *op){
    ghostty_text_s data={0};
    BOOL full=[op isEqual:@"allContents"];
    ghostty_selection_s range={
        .top_left={.tag=full?GHOSTTY_POINT_SCREEN:GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=full?GHOSTTY_POINT_SCREEN:GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}};
    BOOL got=[op isEqual:@"selectedText"]?ghostty_surface_read_selection(v.surface,&data):ghostty_surface_read_text(v.surface,range,&data);
    if(!got)return @"";
    NSString *text=[[NSString alloc] initWithBytes:data.text length:data.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&data);
    return text ?: @"";
}
extern void wb_shortcut_commands(void *,void (*)(void *,const char *,const char *,const char *,const char *));
static void wbShortcutCommand(void *ptr,const char *action,const char *title,const char *desc,const char *key){
    NSMutableArray *commands=(__bridge NSMutableArray *)ptr;
    [commands addObject:@{@"action":@(action),@"title":@(title),@"description":@(desc),@"id":@(key)}];
}
static BOOL wbIntentInput(WBTerminal *v,NSString *op,NSDictionary *args){
    NSMutableDictionary *input=[args mutableCopy];
    input[@"action"]=[args[@"action"] isEqual:@"release"]?@((uint32_t)'GIrl'):([args[@"action"] isEqual:@"repeat"]?@((uint32_t)'GIrr'):@((uint32_t)'GIpr'));
    if([op isEqual:@"text"])return wbInput(nil,v,input,args[@"text"],'InTx')!=nil;
    if([op isEqual:@"key"])return wbInput(nil,v,input,args[@"key"],'SKey')!=nil;
    if([op isEqual:@"position"])return wbInput(nil,v,input,nil,'SMPs')!=nil;
    if([op isEqual:@"button"]){
        NSUInteger index=[@[@"left",@"right",@"middle",@"four",@"five",@"six",@"seven",@"eight",@"nine",@"ten",@"eleven"] indexOfObject:args[@"button"]];
        return index!=NSNotFound && wbInput(nil,v,input,@(index+1),'SMBt')!=nil;
    }
    if([op isEqual:@"scroll"]){
        input[@"momentum"]=@{@"1":@((uint32_t)'SMbg'),@"2":@((uint32_t)'SMst'),@"3":@((uint32_t)'SMch'),@"4":@((uint32_t)'SMen'),@"5":@((uint32_t)'SMcn'),@"6":@((uint32_t)'SMmb')}[args[@"momentum"]] ?: @0;
        return wbInput(nil,v,input,nil,'SMSc')!=nil;
    }
    return NO;
}
#ifdef WB_FIXTURES
// Hold the same request across a real split close. Only the target identity
// is retained; the request is never enqueued and cannot execute a command.
BOOL wb_fixture_intent_target(NSString *identifier,int32_t phase){
    static WBWindowRequest *pending;
    if(!testing || !NSThread.isMainThread || !wbIntentAllowed(NO))return NO;
    if(phase==2){
        WBScriptTerminal *parent=wbIntentParent();
        return wbQuick && wbTab(wbQuick).current && !wbIntentParentInWindow(wbQuick) &&
            [identifier isEqual:parent.identifier] && parent.view.window!=wbQuick &&
            wbFixtureBadgeCount(parent.view,wbTab(wbQuick).current.view,2);
    }
    if(phase==0){
        WBScriptTerminal *item=wbIntentTarget(identifier);
        if(!item || wbTab(item.view.window).members.count<2)return NO;
        WBTerminal *other=nil;
        for(WBScriptTerminal *sibling in wbTab(item.view.window).members){
            if(sibling!=item && wbIntentLive(sibling)){other=sibling.view;break;}
        }
        if(!wbFixtureBadgeCount(item.view,other,1))return NO;
        pending=[WBWindowRequest new];
        pending.terminal=item;
        pending.targeted=YES;
        pending.window=item.view.window;
        pending.operation='NTab';
        pending.configuration=wbParseConfiguration(nil,@{});
        pending.reply=^(NSArray *rows,WBIntentStatus status){};
    }
    if(!pending || !pending.window || ![identifier isEqual:pending.terminal.identifier])return NO;
    void *host=(__bridge void *)pending.window.contentView;
    void *request=(__bridge void *)pending;
    uint32_t direction=0;
    const char *directory=NULL;
    bool targeted=false;
    uint32_t code=wb_request_info(request,&direction,&directory,&targeted);
    BOOL match=wb_request_matches(request,host,NULL);
    if(phase==0)return match && code=='NTab' && targeted &&
        wb_request_matches(request,host,(__bridge void *)pending.terminal.view);
    BOOL result=!match && !code && wbTab(pending.window).members.count==1 &&
        wbIntentLive(wbTab(pending.window).current) && !wbIntentTarget(identifier);
    pending=nil;
    return result;
}
#endif
void wb_intent_request(NSDictionary *args,WBIntentReply reply){
    NSString *op=args[@"op"],*uid=args[@"id"];
    if(!NSThread.isMainThread||!wbBaseConfig||!wbEnqueue){reply(nil,WBIntentStatusAppUnavailable);return;}
    if(!wbIntentAllowed(![op isEqual:@"entity"])){reply(nil,WBIntentStatusPermissionDenied);return;}
    if([op isEqual:@"authorizeDetails"]){reply(@[],WBIntentStatusSuccess);return;}
    if([op isEqual:@"list"]){
        NSMutableArray *rows=[NSMutableArray array];
        for(NSWindow *window in NSApp.windows)for(WBScriptTerminal *item in wbTab(window).members){
            NSDictionary *row=wbIntentRow(item);
            if(row)[rows addObject:row];
        }
        reply(rows,WBIntentStatusSuccess);return;
    }
    NSMutableArray *commands=[NSMutableArray array];
    if([op isEqual:@"commands"]||[op isEqual:@"palette"]){
        wb_shortcut_commands((__bridge void *)commands,wbShortcutCommand);
        if([op isEqual:@"commands"]){
            reply(commands,WBIntentStatusSuccess);return;
        }
    }
    WBScriptTerminal *target=wbIntentTarget(uid);
    if(uid&&!target){reply(nil,WBIntentStatusSurfaceNotFound);return;}
    if([op isEqual:@"entity"]){
        NSDictionary *row=wbIntentRow(target);
        reply(row?@[row]:nil,row?WBIntentStatusSuccess:WBIntentStatusSurfaceNotFound);return;
    }
    NSDictionary *directions=@{@"split:left":@((uint32_t)'GSlf'),@"split:right":@((uint32_t)'GSrt'),@"split:up":@((uint32_t)'GSup'),@"split:down":@((uint32_t)'GSdn')};
    NSNumber *operation=@{@"window":@((uint32_t)'NWin'),@"tab":@((uint32_t)'NTab'),@"focus":@((uint32_t)'Fcus'),@"close":@((uint32_t)'Clos'),@"quick":@((uint32_t)'Quik')}[op];
    if(operation||directions[op]){
        if(!target && (directions[op]||[op isEqual:@"tab"]||[op isEqual:@"window"]))target=wbIntentParent();
        if(!target && (directions[op]||[op isEqual:@"focus"]||[op isEqual:@"close"])){reply(nil,WBIntentStatusSurfaceNotFound);return;}
        WBWindowRequest *req=[WBWindowRequest new];
        req.configuration=wbParseConfiguration(nil,args);
        req.operation=operation?operation.unsignedIntValue:'Splt';
        req.newQuick=req.operation=='Quik' && !wbQuick;
        req.direction=[directions[op] unsignedIntValue];
        req.window=target.view.window;req.targeted=target!=nil;req.terminal=target;req.reply=reply;
        if(!req.configuration||!wbEnqueue((__bridge void *)req)){reply(nil,WBIntentStatusFailed);return;}
        CFRetain((__bridge CFTypeRef)req);
        return;
    }
    WBTerminal *v=wbIntentLive(target);
    if(!v){reply(nil,WBIntentStatusSurfaceNotFound);return;}
    if([op isEqual:@"title"]||[op isEqual:@"workingDirectory"]){
        reply(@[@{@"value":wbIntentRow(target)[[op isEqual:@"title"]?@"title":@"directory"]}],WBIntentStatusSuccess);return;
    }
    if([@[@"allContents",@"selectedText",@"visibleText"] containsObject:op]){
        reply(@[@{@"value":wbIntentText(v,op)}],WBIntentStatusSuccess);return;
    }
    if(v.locked){reply(nil,WBIntentStatusReadOnly);return;}
    if([op isEqual:@"binding"]||[op isEqual:@"palette"]){
        NSString *action=args[@"action"];
        if(!wbScriptString(action)){reply(nil,WBIntentStatusFailed);return;}
        if([op isEqual:@"palette"]){
            BOOL found=NO;
            for(NSDictionary *item in commands){
                NSString *identity=[NSString stringWithFormat:@"%@:%@",target.identifier,item[@"id"]];
                if([identity isEqual:args[@"commandID"]] && [action isEqual:item[@"action"]]){found=YES;break;}
            }
            if(!found){reply(nil,WBIntentStatusFailed);return;}
        }
        BOOL ok=ghostty_surface_binding_action(v.surface,action.UTF8String,[action lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
        reply(@[@{@"value":ok?@"1":@"0"}],WBIntentStatusSuccess);return;
    }
    BOOL ok=wbIntentInput(v,op,args);
    reply(ok?@[]:nil,ok?WBIntentStatusSuccess:WBIntentStatusFailed);
}
