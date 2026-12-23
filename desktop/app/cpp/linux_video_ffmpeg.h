// SPDX-License-Identifier: GPL-3.0-or-later
// FFmpeg, loaded at runtime, and the hardware devices it can use. For linux_video_codec.cpp
// only: it's all internal to that file.
#pragma once

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavutil/channel_layout.h>
#include <libavutil/dict.h>
#include <libavutil/hwcontext.h>
#include <libavutil/opt.h>
}

#include <algorithm>
#include <cstddef>
#include <cstdio>
#include <dlfcn.h>
#include <filesystem>
#include <memory>
#include <stdexcept>
#include <string>
#include <system_error>
#include <vector>

#define STRINGIFY_IMPL(value) #value
#define STRINGIFY(value) STRINGIFY_IMPL(value)

namespace {

struct CloseLibrary
{
    void operator()(void* handle) const { dlclose(handle); }
};
using Library = std::unique_ptr<void, CloseLibrary>;

template<typename T>
T symbol(void* library, const char* name)
{
    auto function = reinterpret_cast<T>(dlsym(library, name));
    if (!function) throw std::runtime_error(std::string("Missing symbol: ") + name);
    return function;
}

// Compile against the installed headers and load only their matching ABI at runtime.
struct Api
{
    Library codec{dlopen("libavcodec.so." STRINGIFY(LIBAVCODEC_VERSION_MAJOR), RTLD_NOW | RTLD_LOCAL)};
    Library util{dlopen("libavutil.so." STRINGIFY(LIBAVUTIL_VERSION_MAJOR), RTLD_NOW | RTLD_LOCAL)};
    decltype(&avcodec_find_encoder_by_name) find_encoder;
    decltype(&avcodec_find_decoder_by_name) find_decoder;
    decltype(&avcodec_get_hw_config) hw_config;
    decltype(&avcodec_alloc_context3) alloc_context;
    decltype(&avcodec_free_context) free_context;
    decltype(&avcodec_open2) open;
    decltype(&avcodec_send_frame) send;
    decltype(&avcodec_receive_packet) receive;
    decltype(&avcodec_send_packet) send_packet;
    decltype(&avcodec_receive_frame) receive_frame;
    decltype(&avcodec_flush_buffers) flush;
    decltype(&av_packet_alloc) packet_alloc;
    decltype(&av_packet_free) packet_free;
    decltype(&av_packet_unref) packet_unref;
    decltype(&av_new_packet) new_packet;
    decltype(&av_frame_alloc) frame_alloc;
    decltype(&av_frame_free) frame_free;
    decltype(&av_frame_unref) frame_unref;
    decltype(&av_frame_get_buffer) frame_buffer;
    decltype(&av_frame_make_writable) frame_writable;
    decltype(&av_frame_copy_props) copy_properties;
    decltype(&av_frame_apply_cropping) crop;
    decltype(&av_hwdevice_ctx_create) device_create;
    decltype(&av_hwdevice_get_type_name) device_name;
    decltype(&av_hwframe_ctx_alloc) frames_alloc;
    decltype(&av_hwframe_ctx_init) frames_init;
    decltype(&av_hwframe_get_buffer) hardware_buffer;
    decltype(&av_hwframe_transfer_data) transfer;
    decltype(&av_buffer_unref) buffer_unref;
    decltype(&av_buffer_ref) buffer_ref;
    decltype(&av_opt_set) option;
    decltype(&av_opt_find) find_option;
    decltype(&av_opt_set_int) integer_option;
    decltype(&av_strerror) error_string;
    decltype(&av_dict_set) dict_set;
    decltype(&av_dict_free) dict_free;
    decltype(&av_channel_layout_default) channel_layout_default;

    Api()
    {
        if (!codec || !util) throw std::runtime_error("Matching FFmpeg runtime libraries are unavailable");
#define LOAD_CODEC(member, function) member = symbol<decltype(member)>(codec.get(), #function)
#define LOAD_UTIL(member, function) member = symbol<decltype(member)>(util.get(), #function)
        LOAD_CODEC(find_encoder, avcodec_find_encoder_by_name);
        LOAD_CODEC(find_decoder, avcodec_find_decoder_by_name);
        LOAD_CODEC(hw_config, avcodec_get_hw_config);
        LOAD_CODEC(alloc_context, avcodec_alloc_context3);
        LOAD_CODEC(free_context, avcodec_free_context);
        LOAD_CODEC(open, avcodec_open2);
        LOAD_CODEC(send, avcodec_send_frame);
        LOAD_CODEC(receive, avcodec_receive_packet);
        LOAD_CODEC(send_packet, avcodec_send_packet);
        LOAD_CODEC(receive_frame, avcodec_receive_frame);
        LOAD_CODEC(flush, avcodec_flush_buffers);
        LOAD_CODEC(packet_alloc, av_packet_alloc);
        LOAD_CODEC(packet_free, av_packet_free);
        LOAD_CODEC(packet_unref, av_packet_unref);
        LOAD_CODEC(new_packet, av_new_packet);
        LOAD_UTIL(frame_alloc, av_frame_alloc);
        LOAD_UTIL(frame_free, av_frame_free);
        LOAD_UTIL(frame_unref, av_frame_unref);
        LOAD_UTIL(frame_buffer, av_frame_get_buffer);
        LOAD_UTIL(frame_writable, av_frame_make_writable);
        LOAD_UTIL(copy_properties, av_frame_copy_props);
        LOAD_UTIL(crop, av_frame_apply_cropping);
        LOAD_UTIL(device_create, av_hwdevice_ctx_create);
        LOAD_UTIL(device_name, av_hwdevice_get_type_name);
        LOAD_UTIL(frames_alloc, av_hwframe_ctx_alloc);
        LOAD_UTIL(frames_init, av_hwframe_ctx_init);
        LOAD_UTIL(hardware_buffer, av_hwframe_get_buffer);
        LOAD_UTIL(transfer, av_hwframe_transfer_data);
        LOAD_UTIL(buffer_unref, av_buffer_unref);
        LOAD_UTIL(buffer_ref, av_buffer_ref);
        LOAD_UTIL(option, av_opt_set);
        LOAD_UTIL(find_option, av_opt_find);
        LOAD_UTIL(integer_option, av_opt_set_int);
        LOAD_UTIL(error_string, av_strerror);
        LOAD_UTIL(dict_set, av_dict_set);
        LOAD_UTIL(dict_free, av_dict_free);
        LOAD_UTIL(channel_layout_default, av_channel_layout_default);
#undef LOAD_CODEC
#undef LOAD_UTIL
    }

    void check(int result, const char* operation) const
    {
        if (result >= 0) return;
        char message[AV_ERROR_MAX_STRING_SIZE]{};
        error_string(result, message, sizeof(message));
        throw std::runtime_error(std::string(operation) + ": " + message);
    }

    void set_optional_option(void* object, const char* name, const char* value) const
    {
        if (find_option(object, name, nullptr, 0, 0))
            check(option(object, name, value, 0), name);
    }
};

const Api& api()
{
    static const Api instance;
    return instance;
}

std::vector<std::string> video_devices(AVHWDeviceType type)
{
    std::vector<std::string> devices;
    if (type == AV_HWDEVICE_TYPE_CUDA) {
        Library driver{dlopen("libcuda.so.1", RTLD_NOW | RTLD_LOCAL)};
        if (driver) {
            const auto initialize = symbol<int (*)(unsigned int)>(driver.get(), "cuInit");
            const auto count_devices = symbol<int (*)(int*)>(driver.get(), "cuDeviceGetCount");
            int count = 0;
            if (initialize(0) == 0 && count_devices(&count) == 0)
                for (int i = 0; i < count; ++i) devices.push_back(std::to_string(i));
        }
    } else if (type == AV_HWDEVICE_TYPE_VAAPI || type == AV_HWDEVICE_TYPE_QSV) {
        std::error_code error;
        std::filesystem::directory_iterator entries("/dev/dri", error), end;
        for (; !error && entries != end; entries.increment(error)) {
            const auto name = entries->path().filename().string();
            if (name.rfind("renderD", 0) == 0 && name.size() > 7
                && name.find_first_not_of("0123456789", 7) == std::string::npos)
                devices.push_back(entries->path().string());
        }
        std::sort(devices.begin(), devices.end());
    }
    if (devices.empty()) devices.emplace_back();
    return devices;
}

struct DeviceOptions
{
    const Api& functions;
    AVDictionary* values = nullptr;
    ~DeviceOptions() { functions.dict_free(&values); }
    void set(const char* key, const char* value) { functions.check(functions.dict_set(&values, key, value, 0), key); }
};

void create_device(const Api& functions, AVHWDeviceType type, const std::string& id, AVBufferRef** device)
{
    DeviceOptions options{functions};
    const char* selected = id.empty() ? nullptr : id.c_str();
    if (type == AV_HWDEVICE_TYPE_QSV) {
        options.set("child_device_type", "vaapi");
        if (selected) options.set("child_device", selected);
        selected = "hw_any";
    }
    functions.check(functions.device_create(device, type, selected, options.values, 0), "Create hardware device");
}

void report(char* buffer, size_t capacity, const std::exception& error)
{
    if (capacity) std::snprintf(buffer, capacity, "%s", error.what());
}

} // namespace
