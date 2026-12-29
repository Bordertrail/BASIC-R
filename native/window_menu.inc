#include "tab_overview.inc"
// GPUI project pages share one NSWindow. Expose them to the Window menu
// without registering fake NSWindows or storing pointers into Rust views.
@interface WBPageCommands : NSObject <NSMenuItemValidation>
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,copy) NSArray<NSString *> *labels;
@property(nonatomic,strong) NSMutableArray<NSMenuItem *> *entries;
@property(nonatomic,strong) NSMutableArray<NSNumber *> *pending;
@property(nonatomic) uint64_t epoch;
@property(nonatomic) NSUInteger active;
@property(nonatomic) BOOL canMove,canMerge,blocked,ordinary;
@property(nonatomic,strong) NSMutableArray<NSMenuItem *> *commands;
- (void)removeCommands;
- (void)removeTitles;
- (void)installCommands;
@end
enum { WBPrevious=-1, WBNext=-2, WBDetach=-3, WBMerge=-4, WBOverview=-5, WBBar=-6 };
static char wbPageStateKey;
static BOOL wbBarWasVisible;
static void wbStoreWindowFrame(NSRect frame);
static __weak NSMenuItem *wbWindowFull;
static __weak WBPageCommands *wbPagesMenu;
static NSHashTable<WBPageCommands *> *wbProjectMenus;
static WBPageCommands *wbPageState(NSWindow *w){
    return objc_getAssociatedObject(w,&wbPageStateKey);
}
@implementation WBPageCommands
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    NSWindow *w=self.window;
    if(!w || w.attachedSheet || self.blocked)return NO;
    WBTabOverview *overview=wbOverview(w);
    if(item.tag>=0)return (NSUInteger)item.tag<self.labels.count;
    if(w!=NSApp.keyWindow && !(overview.picker && overview.picker==NSApp.keyWindow) &&
        ![overview.windows containsObject:NSApp.keyWindow])return NO;
    if(self.ordinary){
        if(item.tag==WBNext || item.tag==WBPrevious || item.tag==WBDetach)
            return w.tabbedWindows.count>1 && !wbFullState(w);
        // Ordinary windows use the AppKit tab group. Do not let an AppKit
        // merge bring unrelated project windows into a terminal group.
        if(item.tag==WBMerge || item.tag==WBBar || item.tag==WBOverview)return NO;
    }
    BOOL zh=[wbWindowFull.title isEqual:@"切换全屏"];
    if(item.tag==WBBar){
        BOOL visible=self.labels.count>1 || w.tabGroup.tabBarVisible;
        wbBarWasVisible=visible;
        item.title=visible?(zh?@"隐藏标签页栏":@"Hide Tab Bar"):(zh?@"显示标签页栏":@"Show Tab Bar");
        return !overview && self.labels.count==1;
    }
    if(item.tag==WBOverview){
        item.title=overview?(zh?@"退出标签页概览":@"Exit Tab Overview"):(zh?@"显示所有标签页":@"Show All Tabs");
        return YES;
    }
    if(overview && (item.tag==WBDetach || item.tag==WBMerge))return NO;
    switch(item.tag){
        case WBPrevious: case WBNext: return self.labels.count>1;
        case WBDetach: return self.canMove;
        case WBMerge: return self.canMerge;
        default: return item.tag>=0 && (NSUInteger)item.tag<self.labels.count;
    }
}
- (void)choose:(NSMenuItem *)item {
    if(![self validateMenuItem:item])return;
    if(item.tag>=0 && !self.window.keyWindow){
        [self.pending addObject:@(item.tag)];
        [self.window makeKeyAndOrderFront:nil];
        return;
    }
    if(self.ordinary){
        NSWindow *w=self.window;
        NSArray<NSWindow *> *group=w.tabbedWindows;
        NSUInteger index=[group indexOfObjectIdenticalTo:w];
        if(group.count<2 || index==NSNotFound)return;
        if(item.tag==WBDetach){[w moveTabToNewWindow:item];return;}
        NSUInteger offset=item.tag==WBNext?1:group.count-1;
        [group[(index+offset)%group.count] makeKeyAndOrderFront:nil];
        return;
    }
    if(item.tag==WBBar){
        NSWindow *w=self.window;
        wbTraceOverview(@"bar0",w);
        w.tabbingMode=NSWindowTabbingModePreferred;
        BOOL automatic=NSWindow.allowsAutomaticWindowTabbing;
        @try{
            NSWindow.allowsAutomaticWindowTabbing=YES;
            [w toggleTabBar:item];
        } @finally {NSWindow.allowsAutomaticWindowTabbing=automatic;}
        wbTraceOverview(@"bar1",w);
        return;
    }
    WBTabOverview *overview=wbOverview(self.window);
    if(overview){
        NSInteger next=item.tag;
        if(next==WBPrevious)next=(self.active+self.labels.count-1)%self.labels.count;
        if(next==WBNext)next=(self.active+1)%self.labels.count;
        [overview choose:next==WBOverview?WBOverviewCancel:next];
        return;
    }
    [self.pending addObject:@(item.tag)];
}
- (void)removeCommands {
    for(NSMenuItem *item in self.commands)[item.menu removeItem:item];
    [self.commands removeAllObjects];
}
- (void)removeTitles {
    for(NSMenuItem *item in self.entries)[item.menu removeItem:item];
    [self.entries removeAllObjects];
}
- (void)resigned:(NSNotification *)event {
    if(!wbOverview(self.window))[self removeCommands];
}
- (void)rememberFrame:(NSNotification *)event {
    NSWindow *w=self.window;
    if(w.visible && !w.miniaturized && !w.inLiveResize && !wbOverview(w) && !wbFullState(w)
       && !(w.styleMask&NSWindowStyleMaskFullScreen) && !NSIsEmptyRect(w.frame))
        wbStoreWindowFrame(w.frame);
}
- (void)closed:(NSNotification *)event {
    [self removeCommands];
    [self removeTitles];
    [wbProjectMenus removeObject:self];
    [NSNotificationCenter.defaultCenter removeObserver:self];
    self.window=nil;
}
- (NSMenuItem *)entry:(NSString *)name tag:(NSInteger)tag key:(NSString *)key flags:(NSEventModifierFlags)flags {
    NSMenuItem *item=[[NSMenuItem alloc] initWithTitle:name action:@selector(choose:) keyEquivalent:key];
    item.target=self;
    item.tag=tag;
    item.keyEquivalentModifierMask=flags;
    [(tag<0?self.commands:self.entries) addObject:item];
    return item;
}
- (void)installCommands {
    NSMenuItem *full=wbWindowFull;
    NSMenu *menu=full.menu;
    if(!menu || !self.window.keyWindow || self.commands.count)return;
    [wbPagesMenu removeCommands];
    wbPagesMenu=self;
    BOOL zh=[full.title isEqual:@"切换全屏"];
    // The disabled AppKit item keeps its last validated title on an
    // ordinary window, where the titlebar style controls visibility.
    NSString *barTitle=wbBarWasVisible?(zh?@"隐藏标签页栏":@"Hide Tab Bar"):(zh?@"显示标签页栏":@"Show Tab Bar");
    NSInteger pos=[menu indexOfItem:full]+2;
    if(pos<menu.numberOfItems && [menu itemAtIndex:pos].separatorItem)pos++;
    [menu insertItem:[self entry:zh?@"显示上一个标签页":@"Show Previous Tab" tag:WBPrevious key:@"\t"
        flags:NSEventModifierFlagControl|NSEventModifierFlagShift] atIndex:pos++];
    [menu insertItem:[self entry:zh?@"显示下一个标签页":@"Show Next Tab" tag:WBNext key:@"\t"
        flags:NSEventModifierFlagControl] atIndex:pos++];
    [menu insertItem:[self entry:zh?@"将标签页移到新窗口":@"Move Tab to New Window" tag:WBDetach key:@"" flags:NSEventModifierFlagCommand] atIndex:pos++];
    [menu insertItem:[self entry:zh?@"合并所有窗口":@"Merge All Windows" tag:WBMerge key:@"" flags:NSEventModifierFlagCommand] atIndex:pos++];
    [menu insertItem:[self entry:barTitle tag:WBBar key:@"" flags:NSEventModifierFlagCommand] atIndex:pos++];
    [menu insertItem:[self entry:zh?@"显示所有标签页":@"Show All Tabs" tag:WBOverview key:@"\\" flags:NSEventModifierFlagCommand|NSEventModifierFlagShift] atIndex:pos++];
    NSMenuItem *divider=NSMenuItem.separatorItem;
    [self.commands addObject:divider];
    [menu insertItem:divider atIndex:pos];
}
- (void)installTitles {
    NSMenu *menu=wbWindowFull.menu;
    if(self.ordinary || !menu || !self.window || !self.labels.count)return;
    // Place virtual siblings next to the real window's AppKit entry. Only
    // their owning window may consume the pending action and matching epoch.
    NSInteger start=menu.numberOfItems;
    while(start>0 && ![menu itemAtIndex:start-1].separatorItem)start--;
    for(NSInteger i=start;i<menu.numberOfItems;i++){
        NSMenuItem *entry=[menu itemAtIndex:i];
        if(entry.target==self.window || [entry.title isEqual:self.window.title]){start=i;break;}
    }
    for(NSUInteger i=0;i<self.labels.count;i++)if(i!=self.active)
        [menu insertItem:[self entry:self.labels[i] tag:(NSInteger)i key:@"" flags:NSEventModifierFlagCommand] atIndex:start++];
}
@end
static WBPageCommands *wbCommandsForWindow(NSWindow *w,BOOL ordinary){
    WBPageCommands *state=wbPageState(w);
    if(state)return state;
    state=[WBPageCommands new];
    state.window=w;
    state.ordinary=ordinary;
    state.commands=[NSMutableArray array];
    state.entries=[NSMutableArray array];
    state.pending=[NSMutableArray array];
    objc_setAssociatedObject(w,&wbPageStateKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [NSNotificationCenter.defaultCenter addObserver:state selector:@selector(resigned:) name:NSWindowDidResignKeyNotification object:w];
    [NSNotificationCenter.defaultCenter addObserver:state selector:@selector(closed:) name:NSWindowWillCloseNotification object:w];
    if(!ordinary){
        for(NSNotificationName name in @[NSWindowDidBecomeMainNotification,NSWindowDidMoveNotification,
                                       NSWindowDidResizeNotification,NSWindowDidEndLiveResizeNotification])
            [NSNotificationCenter.defaultCenter addObserver:state selector:@selector(rememberFrame:) name:name object:w];
        if(w.mainWindow)[state rememberFrame:nil];
    }
    [wbProjectMenus addObject:state];
    return state;
}
static void wbInstallWindowCommands(NSMenuItem *full) {
    if(!wbProjectMenus)wbProjectMenus=[NSHashTable weakObjectsHashTable];
    if(wbWindowFull==full)return;
    wbWindowFull=full;
    for(WBPageCommands *state in wbProjectMenus.allObjects){
        [state removeCommands];
        [state removeTitles];
        [state installCommands];
        [state installTitles];
    }
}
static void wbOrdinaryCommands(NSWindow *w){
    if(!w.keyWindow || w==wbQuick || !wbWindowFull.menu)return;
    WBPageCommands *owner=wbCommandsForWindow(w,YES);
    [owner installCommands];
    // AppKit rebuilds the window list when a new shell gets its title.
    // Move any separated virtual siblings back next to the owning window.
    for(WBPageCommands *project in wbProjectMenus){
        if(!project.entries.count)continue;
        NSMenu *menu=wbWindowFull.menu;
        NSInteger i=[menu indexOfItem:project.entries.lastObject];
        if(i>=0 && i+1<menu.numberOfItems && [[menu itemAtIndex:i+1].title isEqual:project.window.title])continue;
        [project removeTitles];
        [project installTitles];
    }
}
NSInteger wb_window_pages(void *ptr,uint64_t epoch,const char *const *titles,size_t count,size_t active,
                          bool blocked,bool canMove,bool canMerge) {
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!wbWindowFull.menu || !w.keyWindow || active>=count)return NSIntegerMin;
    WBPageCommands *state=wbCommandsForWindow(w,NO);
    [state installCommands];
    state.blocked=blocked;
    state.canMove=canMove;
    state.canMerge=canMerge;
    BOOL changed=state.labels.count!=count || state.active!=active;
    if(!changed)for(size_t i=0;i<count;i++){
        if(strcmp(state.labels[i].UTF8String,titles[i])){changed=YES;break;}
    }
    // Never dispatch an index against a reordered/closed group.
    if(state.epoch!=epoch)[state.pending removeAllObjects];
    state.epoch=epoch;
    if(changed){
        [state removeTitles];
        NSMutableArray *labels=[NSMutableArray arrayWithCapacity:count];
        for(size_t i=0;i<count;i++)[labels addObject:[NSString stringWithUTF8String:titles[i]]];
        state.active=active;
        state.labels=labels;
        [state installTitles];
    }
    if(!state.pending.count)return NSIntegerMin;
    NSInteger command=state.pending.firstObject.integerValue;
    [state.pending removeObjectAtIndex:0];
    return blocked?NSIntegerMin:command;
}

void wb_changing_window_title(void *ptr){
    // A custom item between AppKit's separator and its first window makes
    // AppKit leave another separator behind on every window title change.
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBPageCommands *state=wbPageState(w);
    if(!state || state.ordinary)return;
    [state removeTitles];
    state.labels=nil;
}
double wb_menu_cascade(void){
    return 1+NSHeight([NSWindow frameRectForContentRect:NSZeroRect styleMask:NSWindowStyleMaskTitled]);
}
void wb_inherit_menu_frame(void *from,void *to){
    NSWindow *source=[(__bridge NSView *)from window], *target=[(__bridge NSView *)to window];
    if(!source || !target || target==source)return;
    NSRect frame=source.frame;
    // The editor's NSWindow survives even when Merge All Windows was
    // invoked from the companion. Adopt the initiating window's frame.
    dispatch_async(dispatch_get_main_queue(),^{
        if(!target.delegate || target.attachedSheet || wbFullState(target) ||
           (target.styleMask&NSWindowStyleMaskFullScreen))return;
        [target setFrame:frame display:YES];
    });
}
