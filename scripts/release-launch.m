// Launch one release subprocess and ask precisely that child to quit.
// The parent never enumerates, activates or addresses other applications.
#import <AppKit/AppKit.h>
#include <libproc.h>
#include <limits.h>
#include <mach/mach_time.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>

// NSBundle and NSRunningApplication can spell /private/var as /var.
// Fail closed unless both names resolve to the same executable path.
static BOOL sameExecutable(NSString *reported, NSString *expected) {
    char resolved[PATH_MAX], target[PATH_MAX];
    return reported.isAbsolutePath && expected.isAbsolutePath &&
        realpath(reported.fileSystemRepresentation, resolved) &&
        realpath(expected.fileSystemRepresentation, target) &&
        strcmp(resolved, target) == 0;
}

static BOOL measure(NSTask *child, NSTimeInterval elapsed) {
    // Only measure the exact live subprocess started by this driver.
    if (!child.running) return NO;
    pid_t pid = child.processIdentifier;
    struct rusage_info_v2 usage = {0};
    if (proc_pid_rusage(pid, RUSAGE_INFO_V2, (rusage_info_t *)&usage) != 0) return NO;
    int len = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, NULL, 0);
    if (len <= 0) return NO;
    NSMutableData *storage = [NSMutableData dataWithLength:len + 32 * sizeof(struct proc_fdinfo)];
    len = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, storage.mutableBytes, (int)storage.length);
    if (len <= 0 || !child.running) return NO;
    mach_timebase_info_data_t timebase = {0};
    if (mach_timebase_info(&timebase) != KERN_SUCCESS || !timebase.denom) return NO;
    double cpu = (usage.ri_user_time + usage.ri_system_time) * (double)timebase.numer / timebase.denom / 1e9;
    fprintf(stderr, "Release sample elapsed=%.3f rss=%llu footprint=%llu fds=%zu cpu_s=%.6f\n",
        elapsed, usage.ri_resident_size, usage.ri_phys_footprint,
        (size_t)len / sizeof(struct proc_fdinfo), cpu);
    return YES;
}

static void tick(void) {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 2) return 2;
        NSString *path = @(argv[1]);
        NSURL *exe = [NSURL fileURLWithPath:path];
        NSBundle *bundle = [NSBundle bundleWithURL:exe.URLByDeletingLastPathComponent
            .URLByDeletingLastPathComponent.URLByDeletingLastPathComponent];
        if (![bundle.bundleIdentifier isEqualToString:@"dev.rustworkbench.app"] ||
            !sameExecutable(bundle.executablePath, path)) return 3;
        NSURL *marker = [NSURL fileURLWithPath:@"started" relativeToURL:
            [NSURL fileURLWithPath:NSFileManager.defaultManager.currentDirectoryPath isDirectory:YES]];
        if ([marker checkResourceIsReachableAndReturnError:nil]) return 4;
        NSTask *child = [[NSTask alloc] init];
        child.executableURL = exe;
        NSMutableDictionary *env = [NSProcessInfo.processInfo.environment mutableCopy];
        NSInteger duration = [env[@"RELEASE_DRIVER_SECONDS"] integerValue];
        if (duration < 0 || duration > 86400) return 7;
        [env removeObjectForKey:@"RELEASE_DRIVER_SECONDS"];
        child.environment = env;
        child.arguments = [NSProcessInfo.processInfo.arguments subarrayWithRange:NSMakeRange(2, argc-2)];
        NSError *error = nil;
        if (![child launchAndReturnError:&error]) {
            NSLog(@"Failed to start %@", error);
            return 5;
        }
        NSInteger result = 6;
        BOOL requested = NO;
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:20];
        NSDate *observed = nil;
        NSTimeInterval nextSample = 0;
        BOOL measured = YES;
        while (child.running && end.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                tick();
                if (requested) continue;
                if (!observed && [marker checkResourceIsReachableAndReturnError:nil]) {
                    observed = NSDate.date;
                    end = [NSDate dateWithTimeIntervalSinceNow:duration+20];
                }
                if (!observed) continue;
                NSTimeInterval elapsed = -observed.timeIntervalSinceNow;
                if (duration && elapsed >= nextSample) {
                    if (!measure(child, elapsed)) measured = NO;
                    nextSample += duration < 60 ? 1 : 15;
                }
                if (elapsed < MAX(1.5, duration)) continue;
                NSRunningApplication *app =
                    [NSRunningApplication runningApplicationWithProcessIdentifier:child.processIdentifier];
                if (!app.finishedLaunching || ![app.bundleIdentifier isEqualToString:bundle.bundleIdentifier]
                        || !sameExecutable(app.executableURL.path, path) || !child.running) continue;
                // An app using applicationShouldTerminate can decline immediate
                // termination and then exit asynchronously through its normal UI.
                BOOL immediate = [app terminate];
                fprintf(stderr,"Release requested quit pid=%d immediate=%d\n",child.processIdentifier,immediate);
                requested = YES;
                end = [NSDate dateWithTimeIntervalSinceNow:10];
            }
        }
        if (child.running) {
            fprintf(stderr, "Release timed out. shell=%d requested=%d\n", observed != nil, requested);
            [child terminate];
            for (int i=0;i<40 && child.running;i++) tick();
            if (child.running) kill(child.processIdentifier, SIGKILL);
        } else if (requested && child.terminationReason == NSTaskTerminationReasonExit &&
                          child.terminationStatus == 0) {
            if (duration) {
                struct rusage usage = {0};
                if (getrusage(RUSAGE_CHILDREN, &usage) != 0) measured = NO;
                double cpu = usage.ru_utime.tv_sec + usage.ru_stime.tv_sec +
                    (usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) * 1e-6;
                fprintf(stderr,"Release children cpu_seconds=%.4f measured=%d\n", cpu, measured);
            }
            result = measured ? 0 : 8;
        } else {
            fprintf(stderr, "Unexpected release exit: status=%d reason=%ld\n",
                child.terminationStatus, (long)child.terminationReason);
        }
        [child waitUntilExit];
        return (int)result;
    }
}
