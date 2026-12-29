#import <Foundation/Foundation.h>
#ifdef WB_FIXTURES
BOOL wb_fixture_intent_target(NSString * _Nonnull identifier, int32_t phase);
#endif
NSData * _Nullable wb_intent_thumbnail(NSString * _Nonnull identifier);
typedef NS_ENUM(int32_t, WBIntentStatus) {
    WBIntentStatusSuccess,
    WBIntentStatusAppUnavailable,
    WBIntentStatusSurfaceNotFound,
    WBIntentStatusPermissionDenied,
    WBIntentStatusReadOnly,
    WBIntentStatusFailed,
};
typedef void (^WBIntentReply)(NSArray<NSDictionary<NSString *,NSString *> *> * _Nullable, WBIntentStatus);
void wb_intent_request(NSDictionary<NSString *, id> * _Nonnull args, WBIntentReply _Nonnull reply);
