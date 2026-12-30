// Only Rust-published workbench windows and live Ghostty surfaces participate.
// Neither a script object nor an old object specifier keeps a terminal alive.
static char wbTabAssociation,wbTerminalAssociation,wbGroupIdentity;
// BASIC distinguishes windows, tab groups and tabs. Keep the prefix and
// hexadecimal form without exporting an AppKit object's memory address.
static NSString *wbScriptID(NSString *prefix){
    NSString *nonce=[NSUUID.UUID.UUIDString.lowercaseString stringByReplacingOccurrencesOfString:@"-" withString:@""];
    return [prefix stringByAppendingString:nonce];
}
static BOOL wbScriptEnabled(void){
    bool enabled=false;
    const char *key="macos-applescript";
    return wbBaseConfig && ghostty_config_get(wbBaseConfig,&enabled,key,strlen(key)) && enabled;
}
static BOOL wbScriptValidate(NSScriptCommand *cmd){
    if(wbScriptEnabled())return YES;
    cmd.scriptErrorNumber=errAEEventNotPermitted;
    cmd.scriptErrorString=@"AppleScript is disabled by the macos-applescript configuration.";
    return NO;
}
@class WBScriptTab,WBScriptWindow;
@interface WBScriptTerminal : NSObject
@property(nonatomic,weak) WBTerminal *view;
@property(nonatomic,copy) NSString *identifier,*program,*overrideTitle,*overrideTab;
@end
@interface WBScriptTab : NSObject
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,copy) NSString *identifier;
@property(nonatomic,copy) NSArray<WBScriptTerminal *> *members;
@property(nonatomic,weak) WBScriptTerminal *current;
-(NSArray *)terminals;
-(NSString *)scriptID;
-(WBScriptTerminal *)focusedTerminal;
@end
@interface WBScriptWindow : NSObject
@property(nonatomic,weak) WBScriptTab *primary;
@property(nonatomic,weak) NSWindowTabGroup *tabGroup;
@property(nonatomic,copy) NSString *identifier;
-(NSArray<WBScriptTab *> *)tabs;
-(WBScriptTab *)selectedTab;
-(NSString *)scriptID;
@end
@interface NSApplication (WBScript)
-(NSArray *)wbTerminals;
-(NSArray *)wbScriptWindows;
@end
static WBScriptTab *wbTab(NSWindow *window){
    return objc_getAssociatedObject(window,&wbTabAssociation);
}
static void wbRememberMainTerminal(NSWindow *window){
    if(window && window!=wbQuick && wbTab(window).members.count)wbLastTerminalMain=window;
}
static BOOL wbIsOrdinaryParent(NSWindow *window){
    return window && window!=wbQuick && wbTab(window)!=nil;
}
static NSWindow *wbPreferredTerminalWindow(void){
    if(wbIsOrdinaryParent(NSApp.mainWindow))return NSApp.mainWindow;
    if(wbIsOrdinaryParent(wbLastTerminalMain))return wbLastTerminalMain;
    for(NSWindow *w in NSApp.windows.reverseObjectEnumerator)if(wbIsOrdinaryParent(w))return w;
    return nil;
}
NSInteger wb_preferred_tab_parent(void){
    NSWindow *w=wbPreferredTerminalWindow();
    return (w.tabGroup.selectedWindow ?: w).windowNumber;
}
static WBScriptTerminal *wbLeaf(WBTerminal *view){
    if(!view)return nil;
    WBScriptTerminal *item=objc_getAssociatedObject(view,&wbTerminalAssociation);
    if(!item){
        item=[WBScriptTerminal new];
        item.identifier=NSUUID.UUID.UUIDString;
        item.view=view;
        objc_setAssociatedObject(view,&wbTerminalAssociation,item,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return item;
}
static NSString *wbNoticeSurface(WBTerminal *v){
    return wbLeaf(v).identifier;
}
static NSString *wbNoticeSubtitle(WBTerminal *v){
    WBScriptTerminal *terminal=wbLeaf(v);
    if(terminal.overrideTitle.length)return terminal.overrideTitle;
    return terminal.program ?: @"";
}
static id wbLookup(NSArray *objects,NSString *identifier){
    if(!wbScriptEnabled() || !identifier.length)return nil;
    for(id object in objects)if([[object scriptID] isEqual:identifier])return object;
    return nil;
}
static NSScriptObjectSpecifier *wbSpecifier(NSObject *parent,NSString *key,NSString *identifier){
    NSScriptClassDescription *desc=(NSScriptClassDescription *)[parent classDescription];
    if(!desc || !identifier.length)return nil;
    return [[NSUniqueIDSpecifier alloc] initWithContainerClassDescription:desc
        containerSpecifier:parent==NSApp?nil:parent.objectSpecifier key:key uniqueID:identifier];
}
static void wbScriptDirectory(void *out,const uint8_t *data,size_t n){
    [(__bridge NSMutableString *)out appendString:[[NSString alloc] initWithBytes:data length:n encoding:NSUTF8StringEncoding] ?: @""];
}
@implementation WBScriptTerminal
-(WBTerminal *)live{
    WBTerminal *v=self.view;
    return wbScriptEnabled() && v.surface && !v.parked && [wbTab(v.window).members containsObject:self]?v:nil;
}
-(NSString *)scriptID{return self.live?self.identifier:@"";}
-(NSString *)title{return self.live?(self.program ?: @""):@"";}
-(NSString *)titleOverride{return self.live?(self.overrideTitle ?: @""):@"";}
-(void)setTitleOverride:(NSString *)value{
    WBTerminal *v=self.live;
    if(!v || ![value isKindOfClass:NSString.class])return;
    v.responseTab=NO;v.titleResponse=value;self.overrideTitle=value;
    wbWakeWindow(v.window);
}
-(NSString *)workingDirectory{
    NSMutableString *path=[NSMutableString string];
    WBTerminal *v=self.live;
    if(v.reportedDirectory.length)return v.reportedDirectory;
    if(v)wb_cwd((__bridge void *)v,(__bridge void *)path,wbScriptDirectory);
    return path.length?path:(v.startingDirectory ?: @"");
}
-(NSInteger)pid{
    WBTerminal *v=self.live;
    return v?ghostty_surface_foreground_pid(v.surface):0;
}
-(NSString *)tty{
    WBTerminal *v=self.live;
    if(!v)return @"";
    ghostty_string_s tty=ghostty_surface_tty_name(v.surface);
    if(!tty.ptr)return @"";
    NSString *result=[[NSString alloc] initWithBytes:tty.ptr length:tty.len encoding:NSUTF8StringEncoding];
    ghostty_string_free(tty);
    return result ?: @"";
}
-(NSScriptObjectSpecifier *)objectSpecifier{return wbSpecifier(NSApp,@"wbTerminals",self.scriptID);}
@end
static NSArray *wbGroup(NSWindow *w){
    if(!w || !wbScriptEnabled())return @[];
    NSMutableArray *tabs=[NSMutableArray array];
    for(NSWindow *window in w.tabbedWindows ?: @[w]){
        WBScriptTab *tab=wbTab(window);
        if(tab)[tabs addObject:tab];
    }
    return tabs;
}
static WBScriptWindow *wbGroupWindow(WBScriptTab *member){
    WBScriptTab *first=wbGroup(member.window).firstObject;
    if(!first)return nil;
    NSWindowTabGroup *tabGroup=first.window.tabGroup;
    NSObject *owner=tabGroup ?: (NSObject *)first.window;
    NSString *identifier=objc_getAssociatedObject(owner,&wbGroupIdentity);
    if(!identifier){
        identifier=wbScriptID(tabGroup?@"tab-group-":@"window-");
        objc_setAssociatedObject(owner,&wbGroupIdentity,identifier,OBJC_ASSOCIATION_COPY_NONATOMIC);
    }
    WBScriptWindow *group=[WBScriptWindow new];
    group.primary=first;
    group.identifier=identifier;
    group.tabGroup=tabGroup;
    return group;
}
static void wbActivateScriptWindow(NSWindow *window,NSScriptCommand *cmd,BOOL activate){
    if(!wbScriptValidate(cmd))return;
    if(!window){
        cmd.scriptErrorNumber=errAEEventFailed;
        cmd.scriptErrorString=activate?@"Window is no longer available.":@"Tab is no longer available.";
        return;
    }
    [window makeKeyAndOrderFront:nil];
    if(activate)[NSApp activate];
}
@implementation WBScriptTab
-(NSString *)scriptID{return wbScriptEnabled() && self.window?self.identifier:@"";}
-(NSString *)title{return wbScriptEnabled()?(self.window.title ?: @""):@"";}
-(NSArray *)terminals{
    if(!wbScriptEnabled())return @[];
    NSMutableArray *result=[NSMutableArray array];
    for(WBScriptTerminal *item in self.members)if(item.live)[result addObject:item];
    return result;
}
-(WBScriptTerminal *)focusedTerminal{
    if(!wbScriptEnabled())return nil;
    for(WBScriptTerminal *t in self.members)if(t.live && t.view==self.window.firstResponder)return t;
    return self.current.live?self.current:self.terminals.firstObject;
}
-(NSString *)titleOverride{return self.focusedTerminal.overrideTab ?: @"";}
-(void)setTitleOverride:(NSString *)value{
    WBScriptTerminal *t=self.focusedTerminal;
    if(!t || ![value isKindOfClass:NSString.class])return;
    t.view.responseTab=YES;t.view.titleResponse=value;t.overrideTab=value;
    wbWakeWindow(t.view.window);
}
-(NSInteger)index{
    NSUInteger idx=[wbGroup(self.window) indexOfObjectIdenticalTo:self];
    return idx==NSNotFound?0:idx+1;
}
-(BOOL)selected{
    return wbScriptEnabled() && self.window && (!self.window.tabGroup || self.window.tabGroup.selectedWindow==self.window);
}
-(id)handleSelectTabCommand:(NSScriptCommand *)cmd{wbActivateScriptWindow(self.window,cmd,NO);return nil;}
-(id)valueInTerminalsWithUniqueID:(NSString *)uid{return wbLookup(self.terminals,uid);}
-(NSScriptObjectSpecifier *)objectSpecifier{return wbSpecifier(wbGroupWindow(self),@"tabs",self.scriptID);}
@end
@implementation WBScriptWindow
-(NSString *)scriptID{return wbScriptEnabled()?(self.identifier ?: @""):@"";}
-(NSArray *)tabs{
    // The primary tab can be reordered or moved into another group.
    NSWindow *window=self.tabGroup.windows.firstObject ?: self.primary.window;
    return wbGroup(window);
}
-(WBScriptTab *)selectedTab{
    for(WBScriptTab *tab in self.tabs)if(tab.selected)return tab;
    return self.tabs.firstObject;
}
-(NSString *)title{return self.selectedTab.title ?: @"";}
-(NSArray *)terminals{
    NSMutableArray *result=[NSMutableArray array];
    for(WBScriptTab *tab in self.tabs)[result addObjectsFromArray:tab.terminals];
    return result;
}
-(id)handleActivateWindowCommand:(NSScriptCommand *)cmd{wbActivateScriptWindow(self.selectedTab.window,cmd,YES);return nil;}
-(id)valueInTabsWithUniqueID:(NSString *)uid{return wbLookup(self.tabs,uid);}
-(id)valueInTerminalsWithUniqueID:(NSString *)uid{return wbLookup(self.terminals,uid);}
-(NSScriptObjectSpecifier *)objectSpecifier{return wbSpecifier(NSApp,@"wbScriptWindows",self.scriptID);}
@end
@implementation NSApplication (WBScript)
-(NSArray *)wbScriptWindows{
    if(!wbScriptEnabled())return @[];
    NSArray *windows=self.orderedWindows;
    NSMutableArray *groups=[NSMutableArray array];
    NSMutableSet *seen=[NSMutableSet set];
    for(NSWindow *window in windows){
        WBScriptTab *tab=wbTab(window);
        if(!tab || [seen containsObject:tab])continue;
        WBScriptWindow *group=wbGroupWindow(tab);
        if(group){[groups addObject:group];[seen addObjectsFromArray:group.tabs];}
    }
    return groups;
}
-(WBScriptWindow *)wbFrontWindow{return self.wbScriptWindows.firstObject;}
-(NSArray *)wbTerminals{
    NSMutableArray *result=[NSMutableArray array];
    if(wbScriptEnabled())for(NSWindow *window in self.windows){
        WBScriptTab *tab=wbTab(window);
        if(tab)[result addObjectsFromArray:tab.terminals];
    }
    return result;
}
-(id)valueInWbScriptWindowsWithUniqueID:(NSString *)uid{return wbLookup(self.wbScriptWindows,uid);}
-(id)valueInWbTerminalsWithUniqueID:(NSString *)uid{return wbLookup(self.wbTerminals,uid);}
@end
void wb_script_titles(void *ptr,const char *title,const char *custom,const char *tab){
    WBScriptTerminal *t=wbLeaf((__bridge WBTerminal *)ptr);
    t.program=[NSString stringWithUTF8String:title];
    t.overrideTitle=[NSString stringWithUTF8String:custom];
    t.overrideTab=[NSString stringWithUTF8String:tab];
}
void wb_script_members(void *host,void *focused,void **panes,size_t count){
    NSWindow *window=[(__bridge NSView *)host window];
    if(!window)return;
    WBScriptTab *tab=wbTab(window);
    if(!tab){
        tab=[WBScriptTab new];tab.window=window;tab.identifier=wbScriptID(@"tab-");
        objc_setAssociatedObject(window,&wbTabAssociation,tab,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    tab.current=wbLeaf((__bridge WBTerminal *)focused);
    BOOL same=count==tab.members.count;
    for(size_t i=0;same && i<count;i++)same=tab.members[i].view==(__bridge WBTerminal *)panes[i];
    if(!same){
        NSMutableArray *items=[NSMutableArray arrayWithCapacity:count];
        for(size_t i=0;i<count;i++)[items addObject:wbLeaf((__bridge WBTerminal *)panes[i])];
        tab.members=items;
    }
    if(window.isMainWindow)wbRememberMainTerminal(window);
}
#ifdef WB_FIXTURES
static BOOL wbScriptTestInput(WBScriptTerminal *item,BOOL enabled);
bool wb_fixture_dictionary(void *ptr,int stage){
    if(!testing)return false;
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    WBScriptTab *tab=wbTab(v.window);
    WBScriptWindow *group=wbGroupWindow(tab);
    WBScriptTerminal *item=wbLeaf(v);
    static NSString *closed=nil;
    if(stage==52)return !wbScriptEnabled() && !NSApp.wbTerminals.count && !NSApp.wbScriptWindows.count && !item.scriptID.length && wbScriptTestInput(item,NO);
    @try{
        [NSScriptSuiteRegistry sharedScriptSuiteRegistry];
        fprintf(stderr,"Dictionary stage=%d enabled=%d tabs=%zu count=%zu id=%d pid=%d tty=%d cwd=%d\n",stage,wbScriptEnabled(),group.tabs.count,tab.terminals.count,item.scriptID.length>0,item.pid>1,item.tty.length>0,item.workingDirectory.length>0);
        fprintf(stderr,"Dictionary cwdmatch=%d report=%d termLookup=%d tabLookup=%d selected=%d index=%zd total=%zu\n",[item.workingDirectory.stringByResolvingSymlinksInPath isEqual:v.startingDirectory.stringByResolvingSymlinksInPath],v.reportedDirectory!=nil,[NSApp valueInWbTerminalsWithUniqueID:item.scriptID]==item,[group valueInTabsWithUniqueID:tab.scriptID]==tab,tab.selected,tab.index,group.terminals.count);
        fprintf(stderr,"Dictionary specifiers=%d %d %d app=%s\n",group.objectSpecifier!=nil,tab.objectSpecifier!=nil,item.objectSpecifier!=nil,NSStringFromClass(NSApp.class).UTF8String);
        if(group.tabs.count!=2 || !item.scriptID.length || item.pid<2 || !item.tty.length || ![item.workingDirectory.stringByResolvingSymlinksInPath isEqual:v.startingDirectory.stringByResolvingSymlinksInPath])return false;
        if([NSApp valueInWbTerminalsWithUniqueID:item.scriptID]!=item || [group valueInTabsWithUniqueID:tab.scriptID]!=tab)return false;
        if(!group.objectSpecifier || !tab.objectSpecifier || !item.objectSpecifier)return false;
        if([item.objectSpecifier objectsByEvaluatingSpecifier]!=item || [tab.objectSpecifier objectsByEvaluatingSpecifier]!=tab ||
           ![[[group.objectSpecifier objectsByEvaluatingSpecifier] scriptID] isEqual:group.scriptID])return false;
        if(stage==19){
            if(!wbScriptTestInput(item,YES))return false;
            item.titleOverride=@"脚本终端";
            return tab.index==2 && tab.selected && tab.terminals.count==1 && group.terminals.count==2;
        }
        if(stage==38){
            closed=item.scriptID;
            return tab.focusedTerminal==item && tab.terminals.count==2 && group.terminals.count==3;
        }
        return stage==46 && closed && ![NSApp valueInWbTerminalsWithUniqueID:closed] && tab.terminals.count==1;
    }@catch(NSException *ex){
        fprintf(stderr,"Dictionary error %s\n",ex.reason.UTF8String);
        return false;
    }
}
#endif

// Native terminal groups contribute one visible window apiece, independent
// of whether AppleScript is enabled. Non-terminal panels have no tab model.
bool wb_cycle_terminal_window(void *ptr,bool previous){
    NSWindow *source=[(__bridge NSView *)ptr window];
    NSMutableArray<NSWindow *> *choices=[NSMutableArray array];
    for(NSWindow *window in NSApp.windows){
        if(!wbTab(window) || !window.visible || window.miniaturized ||
           (window.tabGroup && window.tabGroup.selectedWindow!=window))continue;
        [choices addObject:window];
    }
    NSUInteger i=[choices indexOfObjectIdenticalTo:source],count=choices.count;
    if(i==NSNotFound || count<2)return false;
    NSWindow *dest=choices[(i+(previous?count-1:1))%count];
    dispatch_async(dispatch_get_main_queue(),^{
        if(dest.visible && !dest.miniaturized && wbTab(dest))[dest makeKeyAndOrderFront:nil];
    });
    return true;
}
bool wb_shift_tab(void *ptr,int amount){
    NSWindow *source=[(__bridge NSView *)ptr window];
    NSWindowTabGroup *group=source.tabGroup;
    NSArray<NSWindow *> *tabs=group.windows.copy;
    NSInteger i=[tabs indexOfObjectIdenticalTo:source];
    if(!amount || tabs.count<2 || i==NSNotFound || source!=group.selectedWindow)return false;
    NSInteger dest=MIN((NSInteger)tabs.count-1,MAX(0,i+(NSInteger)amount));
    if(i==dest)return false;
    dispatch_async(dispatch_get_main_queue(),^{
        if(source!=group.selectedWindow || ![group.windows isEqualToArray:tabs])return;
        NSInteger delta=dest<i?-1:1;
        for(NSInteger n=i+delta;n!=dest+delta;n+=delta){
            [group removeWindow:tabs[n]];
            [source addTabbedWindow:tabs[n] ordered:delta<0?NSWindowAbove:NSWindowBelow];
        }
    });
    return true;
}
