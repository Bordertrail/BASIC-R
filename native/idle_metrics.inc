// Linked only into the instrumented binary. Probe our own task, never another app.
#include <mach/mach.h>
#include <sys/resource.h>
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
