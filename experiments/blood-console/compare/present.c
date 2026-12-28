// Explicit layer for single-device, single-window probes. Compile either
// submission timestamps or memory tracing, never both in a timing run.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <vulkan/vk_layer.h>

static VkInstance instance;
static VkDevice device;
static PFN_vkGetInstanceProcAddr next_instance;
static PFN_vkGetDeviceProcAddr next_device;
static int fd;
#ifdef LINX_ALLOCATIONS
#include "allocations.inc"
#else
static PFN_vkQueuePresentKHR present;
#ifdef LINX_FEEDBACK
#include "feedback.inc"
#endif
#endif

static VkResult VKAPI_CALL open_instance(const VkInstanceCreateInfo *info,
        const VkAllocationCallbacks *alloc, VkInstance *out) {
    if (instance) return VK_ERROR_INITIALIZATION_FAILED;
#ifndef LINX_ALLOCATIONS
    const char *sink = getenv("LINX_PRESENT_FD");
    if (!sink || (fd = atoi(sink)) < 3) return VK_ERROR_INITIALIZATION_FAILED;
#endif
    VkLayerInstanceCreateInfo *chain = (VkLayerInstanceCreateInfo *)info->pNext;
    while (chain && (chain->sType != VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO ||
                     chain->function != VK_LAYER_LINK_INFO))
        chain = (VkLayerInstanceCreateInfo *)chain->pNext;
    if (!chain || !chain->u.pLayerInfo) return VK_ERROR_INITIALIZATION_FAILED;
    next_instance = chain->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)next_instance(NULL, "vkCreateInstance");
    if (!create) return VK_ERROR_INITIALIZATION_FAILED;
    VkResult result = create(info, alloc, out);
    if (result == VK_SUCCESS) instance = *out;
    return result;
}

static VkResult VKAPI_CALL open_device(VkPhysicalDevice gpu, const VkDeviceCreateInfo *info,
        const VkAllocationCallbacks *alloc, VkDevice *out) {
    if (device) return VK_ERROR_INITIALIZATION_FAILED;
    VkLayerDeviceCreateInfo *chain = (VkLayerDeviceCreateInfo *)info->pNext;
    while (chain && (chain->sType != VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO ||
                     chain->function != VK_LAYER_LINK_INFO))
        chain = (VkLayerDeviceCreateInfo *)chain->pNext;
    if (!chain || !chain->u.pLayerInfo) return VK_ERROR_INITIALIZATION_FAILED;
    next_device = chain->u.pLayerInfo->pfnNextGetDeviceProcAddr;
    PFN_vkCreateDevice create = (PFN_vkCreateDevice)
        chain->u.pLayerInfo->pfnNextGetInstanceProcAddr(instance, "vkCreateDevice");
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    if (!create) return VK_ERROR_INITIALIZATION_FAILED;
    VkResult result = create(gpu, info, alloc, out);
    if (result == VK_SUCCESS) {
        device = *out;
#ifdef LINX_ALLOCATIONS
        start_trace(gpu);
#else
        present = (PFN_vkQueuePresentKHR)next_device(device, "vkQueuePresentKHR");
#endif
    }
    return result;
}

#ifndef LINX_ALLOCATIONS
static VkResult VKAPI_CALL queue_present(VkQueue queue, const VkPresentInfoKHR *info) {
    if (!present || info->swapchainCount != 1) abort();
#ifdef LINX_FEEDBACK
    int64_t entered = request_feedback();
#endif
    VkResult result = present(queue, info);
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) abort();
#ifdef LINX_FEEDBACK
    int64_t sample[] = { serial, entered, ts.tv_sec * INT64_C(1000000000) + ts.tv_nsec, result };
#else
    int64_t sample[] = { ts.tv_sec * INT64_C(1000000000) + ts.tv_nsec, result };
#endif
    if (write(fd, sample, sizeof sample) != sizeof sample) abort();
    return result;
}
#endif

static PFN_vkVoidFunction VKAPI_CALL device_proc(VkDevice d, const char *name) {
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)device_proc;
#ifdef LINX_ALLOCATIONS
    if (!strcmp(name, "vkAllocateMemory")) return (PFN_vkVoidFunction)trace_allocate;
    if (!strcmp(name, "vkFreeMemory")) return (PFN_vkVoidFunction)trace_free;
#else
    if (!strcmp(name, "vkQueuePresentKHR") && present) return (PFN_vkVoidFunction)queue_present;
#endif
    return next_device ? next_device(d, name) : NULL;
}

static PFN_vkVoidFunction VKAPI_CALL instance_proc(VkInstance i, const char *name) {
    if (!strcmp(name, "vkGetInstanceProcAddr")) return (PFN_vkVoidFunction)instance_proc;
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)device_proc;
    if (!strcmp(name, "vkCreateInstance")) return (PFN_vkVoidFunction)open_instance;
    if (!strcmp(name, "vkCreateDevice")) return (PFN_vkVoidFunction)open_device;
#ifdef LINX_FEEDBACK
    if (!strcmp(name, "vkCreateWaylandSurfaceKHR")) return (PFN_vkVoidFunction)open_wayland;
    if (!strcmp(name, "vkDestroySurfaceKHR")) return (PFN_vkVoidFunction)close_wayland;
#endif
#ifdef LINX_ALLOCATIONS
    if (!strcmp(name, "vkAllocateMemory")) return (PFN_vkVoidFunction)trace_allocate;
    if (!strcmp(name, "vkFreeMemory")) return (PFN_vkVoidFunction)trace_free;
#else
    if (!strcmp(name, "vkQueuePresentKHR")) return (PFN_vkVoidFunction)queue_present;
#endif
    return next_instance ? next_instance(i, name) : NULL;
}

VKAPI_ATTR VkResult VKAPI_CALL vkNegotiateLoaderLayerInterfaceVersion(VkNegotiateLayerInterface *v) {
    if (v->loaderLayerInterfaceVersion < 2) return VK_ERROR_INITIALIZATION_FAILED;
    v->loaderLayerInterfaceVersion = 2;
    v->pfnGetInstanceProcAddr = instance_proc;
    v->pfnGetDeviceProcAddr = device_proc;
    v->pfnGetPhysicalDeviceProcAddr = NULL;
    return VK_SUCCESS;
}
