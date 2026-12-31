#import <CoreServices/CoreServices.h>

// The stream owns its callback context until invalidation. Keep the state
// alive across queued startup and teardown even for very short-lived tabs.
extern void wb_events_release(void *);
@interface WBEvents : NSObject {
@public
    FSEventStreamRef stream;
    NSString *root;
    void *buffer;
    atomic_int status;
}
@end
@implementation WBEvents
- (void)dealloc { wb_events_release(buffer); }
@end

extern void wb_project_events(void *, const char *, const char *const *, size_t);

static dispatch_queue_t wb_events_queue(void) {
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        queue = dispatch_queue_create("dev.rustworkbench.files",
            dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0));
    });
    return queue;
}

static void wb_changed(ConstFSEventStreamRef stream, void *info, size_t count,
                       void *paths, const FSEventStreamEventFlags flags[],
                       const FSEventStreamEventId ids[]) {
    WBEvents *events = (__bridge WBEvents *)info;
    // Let Rust filter generated paths before applying the 512-entry caps.
    // A dropped batch must never be mistaken for a partial directory update.
    const FSEventStreamEventFlags lost = kFSEventStreamEventFlagMustScanSubDirs |
        kFSEventStreamEventFlagUserDropped | kFSEventStreamEventFlagKernelDropped |
        kFSEventStreamEventFlagRootChanged | kFSEventStreamEventFlagEventIdsWrapped;
    for (size_t i = 0; i < count; i++) {
        if (flags[i] & lost) {
            wb_project_events(events->buffer, NULL, NULL, 0);
            return;
        }
    }
    if (count) wb_project_events(events->buffer, events->root.fileSystemRepresentation, paths, count);
}

void *wb_events_start(const char *path, void *buffer) {
    WBEvents *events = [WBEvents new];
    events->buffer = buffer;
    events->root = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:path length:strlen(path)];
    if (!events->root) return NULL;
    atomic_init(&events->status, 0);
    dispatch_async(wb_events_queue(), ^{
        FSEventStreamContext context = {0, (__bridge void *)events, CFRetain, CFRelease, NULL};
        FSEventStreamRef stream = FSEventStreamCreate(NULL, wb_changed, &context,
            (__bridge CFArrayRef)@[events->root], kFSEventStreamEventIdSinceNow,
            0.15, kFSEventStreamCreateFlagFileEvents);
        if (stream) {
            FSEventStreamSetDispatchQueue(stream, wb_events_queue());
            if (FSEventStreamStart(stream)) {
                events->stream = stream;
                atomic_store(&events->status, 1);
                wb_project_events(events->buffer, NULL, NULL, 0);
                return;
            }
            FSEventStreamInvalidate(stream);
            FSEventStreamRelease(stream);
        }
        atomic_store(&events->status, -1);
    });
    return (__bridge_retained void *)events;
}

int wb_events_status(void *handle) {
    WBEvents *events = (__bridge WBEvents *)handle;
    return atomic_load(&events->status);
}

void wb_events_stop(void *handle) {
    WBEvents *events = (__bridge_transfer WBEvents *)handle;
    dispatch_async(wb_events_queue(), ^{
        if (!events->stream) return;
        FSEventStreamStop(events->stream);
        FSEventStreamInvalidate(events->stream);
        FSEventStreamRelease(events->stream);
        events->stream = NULL;
    });
}
