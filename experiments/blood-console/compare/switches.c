// Optional private benchmark observer. Only the child main thread is
// attached. Record monotonic scheduler transitions, never samples of code.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/perf_event.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static struct perf_event_mmap_page *page;
static size_t bytes;
static int fd = -1;

void release_switches(void) {
    if (page) munmap(page, bytes);
    if (fd >= 0) close(fd);
    page = NULL;
    fd = -1;
}

int watch_switches(int pid) {
    if (pid <= 0 || fd >= 0 || !getenv("LINX_BENCHMARK_PRIVATE")) return -EINVAL;
    struct perf_event_attr attr = {
        .type = PERF_TYPE_SOFTWARE, .size = sizeof attr, .config = PERF_COUNT_SW_DUMMY,
        .exclude_kernel = 1, .exclude_hv = 1, .disabled = 1, .context_switch = 1,
        .sample_id_all = 1, .sample_type = PERF_SAMPLE_TIME, .use_clockid = 1,
        .clockid = CLOCK_MONOTONIC, .read_format = PERF_FORMAT_LOST
    };
    fd = syscall(SYS_perf_event_open, &attr, pid, -1, -1, PERF_FLAG_FD_CLOEXEC);
    if (fd < 0) return -errno;
    bytes = 65 * (size_t)sysconf(_SC_PAGESIZE);
    page = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (page == MAP_FAILED || ioctl(fd, PERF_EVENT_IOC_ENABLE, 0)) {
        int error = errno;
        if (page == MAP_FAILED) page = NULL;
        release_switches();
        return -error;
    }
    return 0;
}

// A single bounded capture, read once after timing. Reject lost records
// instead of extrapolating. The caller releases the mapping after parsing.
int read_switches(const void **data) {
    uint64_t counters[2];
    if (ioctl(fd, PERF_EVENT_IOC_DISABLE, 0)) return -errno;
    if (read(fd, counters, sizeof counters) != sizeof counters) return -EIO;
    uint64_t head = __atomic_load_n(&page->data_head, __ATOMIC_ACQUIRE);
    if (counters[1] || head > page->data_size || page->data_tail ||
        page->data_offset + page->data_size > bytes) return -EOVERFLOW;
    *data = (const char *)page + page->data_offset;
    return (int)head;
}
