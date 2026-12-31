// Linked only into the instrumented binary. Probe our own task, never another app.
#include <mach/mach.h>
#include <sys/resource.h>

// A layer may still point to an empty, reclaimable IOSurface after a switch.
// In the isolated fixture the first rows contain the shell's readiness text.
// Accept a mounted frame only when ink spans more than one cursor width.
static bool wbFrameHasText(IOSurfaceRef frame) {
    const size_t w=IOSurfaceGetWidth(frame), h=MIN(IOSurfaceGetHeight(frame),160);
    const size_t stride=IOSurfaceGetBytesPerRow(frame);
    if (!w || !h || IOSurfaceGetBytesPerElement(frame)!=4 || w>stride/4 ||
        h>IOSurfaceGetAllocSize(frame)/stride || IOSurfaceLock(frame,kIOSurfaceLockReadOnly,NULL)) return false;
    const uint8_t *pixels=IOSurfaceGetBaseAddress(frame);
    size_t left=w, right=0;
    if (pixels) for (size_t y=0; y<h; y+=2) {
        const uint8_t *row=pixels+y*stride;
        for (size_t x=0; x<w; x+=2) {
            if (abs(row[4*x+1]-pixels[1])<32)continue;
            left=MIN(left,x);
            right=MAX(right,x);
        }
        if (right>left+64)break;
    }
    return IOSurfaceUnlock(frame,kIOSurfaceLockReadOnly,NULL)==0 && right>left+64;
}

uint64_t wb_frame_bytes(void *ptr, bool foreground) {
    WBTerminal *view=(__bridge WBTerminal *)ptr;
    if (!view.surface || (foreground && (!view.window || view.hiddenOrHasHiddenAncestor ||
        view.paneHidden || view.window.firstResponder!=view))) return 0;
    CALayer *layer=view.layer;
    id contents=layer.contents;
    IOSurfaceRef frame=contents && CFGetTypeID((__bridge CFTypeRef)contents)==IOSurfaceGetTypeID()
        ? (__bridge IOSurfaceRef)contents : NULL;
    if (!foreground) {
        // Query only. Never change the lifetime or contents of a hidden layer.
        uint32_t purgeable=kIOSurfacePurgeableKeepCurrent;
        if(frame)IOSurfaceSetPurgeable(frame,kIOSurfacePurgeableKeepCurrent,&purgeable);
        fprintf(stderr,"WBStorage hidden=%d id=%u seed=%u purgeable=%u\n",
            view.paneHidden && (!view.window || view.hiddenOrHasHiddenAncestor),
            frame ? IOSurfaceGetID(frame) : 0,frame ? IOSurfaceGetSeed(frame) : 0,purgeable);
    }
    if (!frame) return 0;
    if (foreground && (IOSurfaceGetWidth(frame)!=(size_t)(CGRectGetWidth(layer.bounds)*layer.contentsScale) ||
                       IOSurfaceGetHeight(frame)!=(size_t)(CGRectGetHeight(layer.bounds)*layer.contentsScale) ||
                       !wbFrameHasText(frame))) return 0;
    return IOSurfaceGetAllocSize(frame);
}

void wb_idle_sample(uint32_t index,uint64_t renders,void *ptr) {
    WBTerminal *view=(__bridge WBTerminal *)ptr;
    task_vm_info_data_t memory={0};
    mach_msg_type_number_t count=TASK_VM_INFO_COUNT;
    if(task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&memory,&count)!=KERN_SUCCESS)return;
    struct rusage times={0};
    if(getrusage(RUSAGE_SELF,&times)!=0)return;
    const uint64_t cpu=(times.ru_utime.tv_sec+times.ru_stime.tv_sec)*1000000ULL+
        times.ru_utime.tv_usec+times.ru_stime.tv_usec;
    task_power_info_v2_data_t power={0};
    count=TASK_POWER_INFO_V2_COUNT;
    const bool gpu=task_info(mach_task_self(),TASK_POWER_INFO_V2,(task_info_t)&power,&count)==KERN_SUCCESS;
    int fdBytes=proc_pidinfo(getpid(),PROC_PIDLISTFDS,0,NULL,0);
    if(fdBytes<=0)return;
    NSMutableData *fds=[NSMutableData dataWithLength:fdBytes+16*sizeof(struct proc_fdinfo)];
    fdBytes=proc_pidinfo(getpid(),PROC_PIDLISTFDS,0,fds.mutableBytes,(int)fds.length);
    if(fdBytes<=0)return;
    fprintf(stderr,"WBIdle n=%u host=%.6f rss=%llu footprint=%llu cpu_us=%llu gpu=%llu gpu_ok=%d fds=%zu renders=%llu visible=%d key=%d\n",
        index,CACurrentMediaTime(),(uint64_t)memory.resident_size,(uint64_t)memory.phys_footprint,cpu,
        power.gpu_energy.task_gpu_utilisation,gpu,(size_t)fdBytes/sizeof(struct proc_fdinfo),renders,
        !!(view.window.occlusionState&NSWindowOcclusionStateVisible),view.window.keyWindow);
}
