// Opt-in diagnostics, compiled into the private worker Vulkan layer only.
// Observe successful device allocations at the API boundary. Driver
// internals, swapchain storage and suballocations are outside this view.
#include <fcntl.h>
#include <stdio.h>

static VkPhysicalDeviceMemoryProperties properties;
static PFN_vkAllocateMemory allocate_memory;
static PFN_vkFreeMemory free_memory;

static void start_trace(VkPhysicalDevice gpu) {
    PFN_vkGetPhysicalDeviceMemoryProperties get = (PFN_vkGetPhysicalDeviceMemoryProperties)
        next_instance(instance, "vkGetPhysicalDeviceMemoryProperties");
    allocate_memory = (PFN_vkAllocateMemory)next_device(device, "vkAllocateMemory");
    free_memory = (PFN_vkFreeMemory)next_device(device, "vkFreeMemory");
    if (!get || !allocate_memory || !free_memory) abort();
    get(gpu, &properties);
    // Handles stay inside the disposable namespace. The sampler exports
    // only block sizes, memory types, flags and lifetimes.
    char path[64];
    snprintf(path, sizeof path, "/tmp/linx/allocations-%d", (int)getpid());
    fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_APPEND | O_CLOEXEC, 0600);
    if (fd < 0) abort();
}

static void record_block(VkDeviceMemory memory, uint64_t size, uint32_t type) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) abort();
    uint64_t row[] = {
        ts.tv_sec * UINT64_C(1000000000) + ts.tv_nsec,
        (uint64_t)memory, size, type, size ? properties.memoryTypes[type].propertyFlags : 0
    };
    if (write(fd, row, sizeof row) != sizeof row) abort();
}

static VkResult VKAPI_CALL trace_allocate(VkDevice d, const VkMemoryAllocateInfo *info,
        const VkAllocationCallbacks *allocator, VkDeviceMemory *out) {
    VkResult result = allocate_memory(d, info, allocator, out);
    if (result == VK_SUCCESS) record_block(*out, info->allocationSize, info->memoryTypeIndex);
    return result;
}

static void VKAPI_CALL trace_free(VkDevice d, VkDeviceMemory memory,
        const VkAllocationCallbacks *allocator) {
    // The driver can reuse the handle immediately after free.
    if (memory) record_block(memory, 0, 0);
    free_memory(d, memory, allocator);
}
