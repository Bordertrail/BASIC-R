#import <UserNotifications/UserNotifications.h>
extern uint32_t wb_finish_actions(uint8_t,bool,uint64_t,uint64_t,uint32_t);
extern CFStringRef wb_notification_duration(uint64_t) CF_RETURNS_RETAINED;
static uint8_t wbFinishMode;
static uint32_t wbFinishActions,wbBellFeatures;
static uint64_t wbFinishAfter;
static double wbBellVolume;
static NSString *wbBellAudio;
static BOOL wbDesktopEnabled;
static NSString *wbNoticeSubtitle(WBTerminal *v);
static NSString *wbNoticeSurface(WBTerminal *v);
enum {WBPresentFromNotice=1, WBPresentWithHighlight=2};
static NSMapTable<NSString *,WBTerminal *> *wbNotices;
static NSHashTable<WBTerminal *> *wbBells;
static BOOL wbFocused(WBTerminal *v){
    return v.window.keyWindow && v.window.firstResponder==v && !v.hiddenOrHasHiddenAncestor;
}
static NSUInteger wbBellWindowCount(void){
    NSMutableSet *windows=[NSMutableSet set];
    if(wbBellFeatures&4)for(WBTerminal *v in wbBells)
        if(v.bell && v.window && v.surface && !v.parked)[windows addObject:v.window];
    return windows.count;
}
static NSString *wbBadgeLabel(NSUInteger count){
    return count>99?@"99+":count?@(count).stringValue:nil;
}
static void wbSetDockBadge(NSString *label){
    if(NSApp.dockTile.badgeLabel==label || [NSApp.dockTile.badgeLabel isEqual:label])return;
    NSApp.dockTile.badgeLabel=label;
    [NSApp.dockTile display];
}
typedef NS_ENUM(NSUInteger,WBBadgePolicy){WBBadgeHide,WBBadgeShow,WBBadgeAsk};
static WBBadgePolicy wbBadgePolicy(UNAuthorizationStatus status,UNNotificationSetting setting){
    if(status==UNAuthorizationStatusNotDetermined)return WBBadgeAsk;
    if(status!=UNAuthorizationStatusAuthorized)return WBBadgeHide;
    if(setting==UNNotificationSettingNotSupported)return WBBadgeAsk;
    return setting==UNNotificationSettingEnabled?WBBadgeShow:WBBadgeHide;
}
static BOOL wbBadgePending;
static void wbSyncDockBadge(void){
    if(testing)return;
    if(!wbBellWindowCount()){wbSetDockBadge(nil);return;}
    // Coalesce a burst of bells. Always recount on the main thread after an
    // asynchronous reply: the user could have focused or closed the split.
    if(wbBadgePending)return;
    wbBadgePending=YES;
    UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
    [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings){
        dispatch_async(dispatch_get_main_queue(),^{
            WBBadgePolicy policy=wbBadgePolicy(settings.authorizationStatus,settings.badgeSetting);
            if(policy==WBBadgeAsk && wbBellWindowCount()){
                [center requestAuthorizationWithOptions:UNAuthorizationOptionBadge completionHandler:^(BOOL granted,NSError *error){
                    dispatch_async(dispatch_get_main_queue(),^{
                        wbBadgePending=NO;
                        wbSetDockBadge(granted && !error?wbBadgeLabel(wbBellWindowCount()):nil);
                    });
                }];
                return;
            }
            wbBadgePending=NO;
            wbSetDockBadge(policy==WBBadgeShow?wbBadgeLabel(wbBellWindowCount()):nil);
        });
    }];
}
static void wbClearBell(WBTerminal *v){
    if(!v.bell)return;
    v.bell=NO;
    [wbBells removeObject:v];
    wbSyncDockBadge();
}
static void wbRing(WBTerminal *v){
    if(!v.surface || v.parked)return;
    if(!wbBells)wbBells=[NSHashTable weakObjectsHashTable];
    v.bell=YES;
    [wbBells addObject:v];
#ifdef WB_FIXTURES
    if(testing){
        if(getenv("WB_RUNTIME_TEST") && (wbBellFeatures&2) && wbBellAudio.length){
            NSSound *sound=[[NSSound alloc]initWithContentsOfFile:wbBellAudio byReference:NO];
            sound.volume=wbBellVolume;
            fprintf(stderr,"Runtime bell loaded=%d duration=%.3f volume=%.2f\n",sound!=nil,sound.duration,sound.volume);
        }
        return;
    }
#endif
    if(wbBellFeatures&1)NSBeep();
    if((wbBellFeatures&2) && wbBellAudio.length){
        NSSound *sound=[[NSSound alloc]initWithContentsOfFile:wbBellAudio byReference:NO];
        sound.volume=wbBellVolume;
        [sound play];
    }
    if(wbBellFeatures&4)[NSApp requestUserAttention:NSInformationalRequest];
    wbSyncDockBadge();
}
uint8_t wb_bell_flags(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.bell?wbBellFeatures:0;
}
uint8_t wb_take_present(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    uint8_t present=v.presentRequested;
    v.presentRequested=NO;
    return present;
}
bool wb_take_finished(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    BOOL finished=v.commandFinished;
    v.commandFinished=NO;
    return finished;
}
static void wbClearNotifications(WBTerminal *v){
    wbClearBell(v);
    if(!v.notifications.count)return;
    NSArray *ids=v.notifications.allObjects;
    [v.notifications removeAllObjects];
    for(NSString *key in ids)[wbNotices removeObjectForKey:key];
    if(!testing)[UNUserNotificationCenter.currentNotificationCenter removeDeliveredNotificationsWithIdentifiers:ids];
}

void wb_park_terminal(void *ptr,bool parked){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    v.parked=parked;
    if(parked){
        v.presentRequested=NO;
        v.commandFinished=NO;
        wbClearNotifications(v);
    }
}
// Only a live notification that belongs to this surface may select it.
// In particular a dismiss or a stale response must never wake a parked tab.
static void wbNoticeResponse(UNNotificationRequest *request,NSString *action){
    BOOL show=[action isEqual:UNNotificationDefaultActionIdentifier] || [action isEqual:@"Show"];
    if(!show && ![action isEqual:UNNotificationDismissActionIdentifier])return;
    NSString *key=request.identifier;
    WBTerminal *v=[wbNotices objectForKey:key];
    if(!v || ![request.content.userInfo[@"surface"] isEqual:wbNoticeSurface(v)])return;
    if(show && v.surface && !v.parked && [v.notifications containsObject:key] &&
       !v.presentRequested)v.presentRequested=WBPresentFromNotice;
    [v.notifications removeObject:key];
    [wbNotices removeObjectForKey:key];
}
static BOOL wbShouldPresentNotice(UNNotificationRequest *request){
    WBTerminal *v=[wbNotices objectForKey:request.identifier];
    // BASIC treats an absent or unrecognized focus flag as true. Only an
    // explicit opt-out can present a notification over the focused surface.
    id flag=request.content.userInfo[@"requireFocus"];
    BOOL requireFocus=![flag isKindOfClass:NSNumber.class] || [flag boolValue];
    return v.surface && !v.parked && v.window && [v.notifications containsObject:request.identifier] &&
        [request.content.userInfo[@"surface"] isEqual:wbNoticeSurface(v)] &&
        (!requireFocus || !wbFocused(v));
}
@interface WBNotificationCenter:NSObject<UNUserNotificationCenterDelegate>
@end
@implementation WBNotificationCenter
- (void)userNotificationCenter:(UNUserNotificationCenter *)center willPresentNotification:(UNNotification *)note withCompletionHandler:(void (^)(UNNotificationPresentationOptions))done{
    dispatch_async(dispatch_get_main_queue(),^{
        BOOL show=wbShouldPresentNotice(note.request);
        done(show?UNNotificationPresentationOptionBanner|UNNotificationPresentationOptionSound:0);
    });
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center didReceiveNotificationResponse:(UNNotificationResponse *)response withCompletionHandler:(void (^)(void))done{
    dispatch_async(dispatch_get_main_queue(),^{
        wbNoticeResponse(response.notification.request,response.actionIdentifier);
        done();
    });
}
@end
static NSString *const wbNoticeCategory=@"BASIC-RTerminal";
static WBNotificationCenter *wbNoticeHandler;
static void wbStartNotices(void){
    if(testing || wbNoticeHandler || !NSBundle.mainBundle.bundleIdentifier)return;
    UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
    wbNoticeHandler=[WBNotificationCenter new];
    center.delegate=wbNoticeHandler;
    UNNotificationAction *show=[UNNotificationAction actionWithIdentifier:@"Show" title:wb_english()?@"Show":@"显示" options:UNNotificationActionOptionForeground];
    [center setNotificationCategories:[NSSet setWithObject:[UNNotificationCategory categoryWithIdentifier:wbNoticeCategory actions:@[show] intentIdentifiers:@[] options:UNNotificationCategoryOptionCustomDismissAction]]];
}
static void wbStopNotices(void){
    if(wbNoticeHandler){
        UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
        if(center.delegate==wbNoticeHandler)center.delegate=nil;
        // Other BASIC-R processes can be running under the same bundle ID.
        NSArray *owned=wbNotices.keyEnumerator.allObjects;
        if(owned.count)[center removeDeliveredNotificationsWithIdentifiers:owned];
        wbNoticeHandler=nil;
    }
    [wbNotices removeAllObjects];
    [wbBells removeAllObjects];
}
static void wbDeliverNotice(WBTerminal *v,NSString *title,NSString *body,BOOL requireFocus){
    if(!v.surface || v.parked || !title || !body || (requireFocus && wbFocused(v)))return;
    UNMutableNotificationContent *content=[UNMutableNotificationContent new];
    content.title=title;
    content.subtitle=wbNoticeSubtitle(v);
    content.body=body;
    content.sound=UNNotificationSound.defaultSound;
    content.categoryIdentifier=wbNoticeCategory;
    content.userInfo=@{@"requireFocus":@(requireFocus),@"surface":wbNoticeSurface(v)};
    NSString *key=NSUUID.UUID.UUIDString;
    UNNotificationRequest *request=[UNNotificationRequest requestWithIdentifier:key content:content trigger:nil];
    if(!wbNotices)wbNotices=[NSMapTable strongToWeakObjectsMapTable];
    if(!v.notifications)v.notifications=[NSMutableSet set];
    [v.notifications addObject:key];
    [wbNotices setObject:v forKey:key];
#ifdef WB_FIXTURES
    if(testing){
        v.lastNotice=request;
        return;
    }
#endif
    UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert|UNAuthorizationOptionSound completionHandler:^(BOOL ok,NSError *error){
        dispatch_async(dispatch_get_main_queue(),^{
            WBTerminal *owner=[wbNotices objectForKey:key];
            if(!ok || !owner.surface || error || (requireFocus && wbFocused(owner))){
                [owner.notifications removeObject:key];
                [wbNotices removeObjectForKey:key];
                return;
            }
            [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:request withCompletionHandler:^(NSError *failure){
                dispatch_async(dispatch_get_main_queue(),^{
                    WBTerminal *live=[wbNotices objectForKey:key];
                    if(!failure && live.surface && !wbFocused(live))return;
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,failure || !live.surface?0:3*NSEC_PER_SEC),dispatch_get_main_queue(),^{
                        [[wbNotices objectForKey:key].notifications removeObject:key];
                        [wbNotices removeObjectForKey:key];
                        [UNUserNotificationCenter.currentNotificationCenter removeDeliveredNotificationsWithIdentifiers:@[key]];
                    });
                });
            }];
        });
    }];
}
static void wbReadNotifications(ghostty_config_t cfg){
    const char *mode=NULL;
    ghostty_config_path_s audio={0};
    wbBellFeatures=12;
    wbBellVolume=0.5;
    wbFinishActions=1;
    wbFinishAfter=5000;
    bool desktop=true;
    ghostty_config_get(cfg,&desktop,"desktop-notifications",strlen("desktop-notifications"));
    wbDesktopEnabled=desktop;
    ghostty_config_get(cfg,&wbBellFeatures,"bell-features",strlen("bell-features"));
    ghostty_config_get(cfg,&audio,"bell-audio-path",strlen("bell-audio-path"));
    wbBellAudio=audio.path?[NSString stringWithUTF8String:audio.path]:nil;
    ghostty_config_get(cfg,&wbBellVolume,"bell-audio-volume",strlen("bell-audio-volume"));
    ghostty_config_get(cfg,&mode,"notify-on-command-finish",strlen("notify-on-command-finish"));
    wbFinishMode=mode && !strcmp(mode,"always")?2:mode && !strcmp(mode,"unfocused")?1:0;
    ghostty_config_get(cfg,&wbFinishActions,"notify-on-command-finish-action",strlen("notify-on-command-finish-action"));
    ghostty_config_get(cfg,&wbFinishAfter,"notify-on-command-finish-after",strlen("notify-on-command-finish-after"));
    if(wbBells)wbSyncDockBadge();
}
static void wbCommandFinished(WBTerminal *v,ghostty_action_command_finished_s info){
    if(!v.surface || v.parked)return;
    v.commandFinished=YES;
    uint32_t actions=wb_finish_actions(wbFinishMode,wbFocused(v),info.duration,wbFinishAfter,wbFinishActions);
    if(actions&1)wbRing(v);
    if(!(actions&2))return;
    NSString *title=info.exit_code<0?@"Command Finished":info.exit_code==0?@"Command Succeeded":@"Command Failed";
    NSString *duration=CFBridgingRelease(wb_notification_duration(info.duration));
    NSString *body=info.exit_code<0?[NSString stringWithFormat:@"Command took %@.",duration]:[NSString stringWithFormat:@"Command took %@ and exited with code %d.",duration,info.exit_code];
    wbDeliverNotice(v,title,body,NO);
}

#ifdef WB_FIXTURES
// Exercise the actual view-to-window mapping without requesting authorization
// or touching the Dock in the isolated process.
static BOOL wbFixtureBadgeCount(WBTerminal *a,WBTerminal *b,NSUInteger expected){
    if(!testing || !a.window || !b.window || a==b || a.bell || b.bell)return NO;
    uint32_t configured=wbBellFeatures;
    wbBellFeatures|=4;
    wbRing(a);
    wbRing(b);
    NSUInteger total=wbBellWindowCount();
    wbBellFeatures&=~4u;
    BOOL gated=wbBellWindowCount()==0;
    wbBellFeatures|=4;
    wbClearBell(b);
    NSUInteger remaining=wbBellWindowCount();
    wbClearBell(a);
    NSUInteger empty=wbBellWindowCount();
    wbBellFeatures=configured;
    fprintf(stderr,"Notice windows=%zu attention_off=%d after_clear=%zu cleared=%zu\n",
        (size_t)total,gated,(size_t)remaining,(size_t)empty);
    return total==expected && gated && remaining==1 && empty==0;
}
bool wb_fixture_present(void *ptr,bool highlight){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || v.parked || v.presentRequested)return false;
    if(highlight){v.presentRequested=WBPresentWithHighlight;return true;}
    wbDeliverNotice(v,@"target",@"private",NO);
    UNNotificationRequest *r=v.lastNotice;
    if(!r || [wbNotices objectForKey:r.identifier]!=v)return false;
    wbNoticeResponse(r,@"Show");
    return v.presentRequested==WBPresentFromNotice;
}
bool wb_fixture_ring(void *ptr,bool ring){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || v.parked)return false;
    if(ring)wbRing(v);else wbClearBell(v);
    return v.bell==ring;
}
bool wb_fixture_notice(void *ptr){
    if(!testing)return false;
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    wbClearNotifications(v);
    if(getenv("WB_NOTICE_SETTINGS_TEST")) {
        [UNUserNotificationCenter.currentNotificationCenter getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings){
            fprintf(stderr,"Notice system bundle=%s approved=%d notDetermined=%d denied=%d badgeEnabled=%d alertsEnabled=%d centerEnabled=%d\n",
                NSBundle.mainBundle.bundleIdentifier.UTF8String,settings.authorizationStatus==UNAuthorizationStatusAuthorized,
                settings.authorizationStatus==UNAuthorizationStatusNotDetermined,settings.authorizationStatus==UNAuthorizationStatusDenied,
                settings.badgeSetting==UNNotificationSettingEnabled,settings.alertSetting==UNNotificationSettingEnabled,
                settings.notificationCenterSetting==UNNotificationSettingEnabled);
        }];
    }
    BOOL gate=wbBadgePolicy(UNAuthorizationStatusAuthorized,UNNotificationSettingEnabled)==WBBadgeShow &&
        wbBadgePolicy(UNAuthorizationStatusAuthorized,UNNotificationSettingDisabled)==WBBadgeHide &&
        wbBadgePolicy(UNAuthorizationStatusNotDetermined,UNNotificationSettingDisabled)==WBBadgeAsk &&
        wbBadgePolicy(UNAuthorizationStatusAuthorized,UNNotificationSettingNotSupported)==WBBadgeAsk &&
        wbBadgePolicy(UNAuthorizationStatusDenied,UNNotificationSettingEnabled)==WBBadgeHide &&
        wbBadgePolicy(UNAuthorizationStatusProvisional,UNNotificationSettingEnabled)==WBBadgeHide &&
        !wbBadgeLabel(0) && [wbBadgeLabel(1) isEqual:@"1"] && [wbBadgeLabel(99) isEqual:@"99"] && [wbBadgeLabel(100) isEqual:@"99+"];
    if(!gate)return false;
    v.lastNotice=nil;
    ghostty_action_command_finished_s info={.exit_code=7,.duration=1999*NSEC_PER_MSEC};
    wbCommandFinished(v,info);
    if(v.bell || v.lastNotice || !wb_take_finished(ptr))return false;
    info.duration=2200*NSEC_PER_MSEC;
    wbCommandFinished(v,info);
    UNNotificationRequest *r=v.lastNotice;
    BOOL valid=(wb_bell_flags(ptr)&24)==24 && wb_take_finished(ptr) && !wb_take_finished(ptr)
        && [r.content.title isEqual:@"Command Failed"] && [r.content.body containsString:@"code 7."]
        && ![r.content.userInfo[@"requireFocus"] boolValue] && [wbNotices objectForKey:r.identifier]==v;
    valid=valid && [r.content.subtitle isEqual:wbNoticeSubtitle(v)];
    UNMutableNotificationContent *mismatch=[r.content mutableCopy];
    mismatch.userInfo=@{@"surface":NSUUID.UUID.UUIDString};
    wbNoticeResponse([UNNotificationRequest requestWithIdentifier:r.identifier content:mismatch trigger:nil],@"Show");
    valid=valid && !wb_take_present(ptr) && [wbNotices objectForKey:r.identifier]==v;
    fprintf(stderr,"Notice badge_policy=%d checked_surface=%d body=%s\n",gate,valid,r.content.body.UTF8String);
    wbNoticeResponse(r,UNNotificationDismissActionIdentifier);
    wbNoticeResponse(r,@"Show");
    valid=valid && !wb_take_present(ptr);
    wbDeliverNotice(v,@"pending action",@"private",NO);
    r=v.lastNotice;
    UNMutableNotificationContent *legacy=[r.content mutableCopy];
    legacy.userInfo=@{@"surface":wbNoticeSurface(v)};
    UNNotificationRequest *fallback=[UNNotificationRequest requestWithIdentifier:r.identifier content:legacy trigger:nil];
    if(!wbFocused(v))fprintf(stderr,"Notice focus key=%d responder=%d hidden=%d occluded=%d\n",
        v.window.keyWindow,v.window.firstResponder==v,v.hiddenOrHasHiddenAncestor,
        !(v.window.occlusionState&NSWindowOcclusionStateVisible));
    BOOL policy=wbFocused(v) && wbShouldPresentNotice(r) && !wbShouldPresentNotice(fallback);
    for(id flag in @[@YES, @"false", @[]]){
        legacy.userInfo=@{@"surface":wbNoticeSurface(v),@"requireFocus":flag};
        policy=policy && !wbShouldPresentNotice([UNNotificationRequest requestWithIdentifier:r.identifier
                                                                                 content:legacy trigger:nil]);
    }
    wbNoticeResponse(r,@"unknown");
    BOOL retained=!wb_take_present(ptr) && wbShouldPresentNotice(r);
    wbNoticeResponse(r,@"Show");
    wbNoticeResponse(r,UNNotificationDefaultActionIdentifier);
    BOOL routed=wb_take_present(ptr)==WBPresentFromNotice && !wb_take_present(ptr) &&
        !wbShouldPresentNotice(r);
    fprintf(stderr,"Notice focused=%d fallback=%d unknown_retained=%d routed_once=%d\n",
        wbFocused(v),policy,retained,routed);
    valid=valid && policy && retained && routed;
    for(NSString *action in @[@"Show",UNNotificationDefaultActionIdentifier]){
        wbDeliverNotice(v,@"routing",@"private",NO);
        r=v.lastNotice;
        wbNoticeResponse(r,action);
        valid=valid && wb_take_present(ptr)==WBPresentFromNotice && !wb_take_present(ptr);
    }
    wbDeliverNotice(v,@"pending",@"private",NO);
    r=v.lastNotice;
    v.presentRequested=WBPresentWithHighlight;
    wb_park_terminal(ptr,true);
    v.lastNotice=nil;
    wbCommandFinished(v,info);
    wbRing(v);
    wbDeliverNotice(v,@"parked",@"test",NO);
    valid=valid && !v.lastNotice && !wb_take_finished(ptr) && !wb_take_present(ptr);
    wbNoticeResponse(r,@"Show");
    valid=valid && !wb_take_present(ptr);
    wb_park_terminal(ptr,false);
    return valid && !v.bell && !v.notifications.count && ![wbNotices objectForKey:r.identifier];
}
#endif
