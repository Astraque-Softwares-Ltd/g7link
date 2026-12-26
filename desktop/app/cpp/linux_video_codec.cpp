// SPDX-License-Identifier: GPL-3.0-or-later
#ifdef G7LINK_BUILTIN_VIDEO
#include "linux_video_builtin.h"
#endif
#include "linux_video_codec.h"
#include "linux_video_aac.h"
#include "linux_video_decoder.h"
#include "linux_video_encoder.h"
#include "linux_video_ffmpeg.h"

#include <cstddef>
#include <cstring>
#include <limits>
#include <stdexcept>

#ifdef G7LINK_BUILTIN_VIDEO
#define G7LINK_VIDEO_RUNTIME_AVAILABLE builtin_video_runtime_available
#else
#define G7LINK_VIDEO_RUNTIME_AVAILABLE g7link_video_runtime_available
#endif

// Whether the FFmpeg this was built against is installed. Only then does its failure to open
// an encoder say anything about this machine (linux_video_dispatch.cpp).
extern "C" bool G7LINK_VIDEO_RUNTIME_AVAILABLE()
{
    try {
        api();
        return true;
    } catch (const std::exception&) {
        return false;
    }
}

extern "C" void* g7link_video_encoder_create(bool hevc, int width, int height, int fps, int bitrate,
                                               char* error, size_t capacity)
{
    try {
        if (width <= 0 || height <= 0 || width % 2 || height % 2 || fps <= 0 || bitrate <= 0)
            throw std::runtime_error("Invalid video encoder dimensions or rate");
        return new EncoderSelection(hevc, width, height, fps, bitrate);
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return nullptr;
    }
}

extern "C" void g7link_video_encoder_destroy(void* encoder) { delete static_cast<EncoderSelection*>(encoder); }
extern "C" bool g7link_video_encoder_next_device(void* pointer, char* error, size_t capacity)
{
    try {
        static_cast<EncoderSelection*>(pointer)->select_next();
        return true;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return false;
    }
}
extern "C" const char* g7link_video_encoder_backend(const void* encoder)
{
    const auto& selected = *static_cast<const EncoderSelection*>(encoder);
    return selected.current ? selected.current->label.c_str() : "unavailable";
}

extern "C" int g7link_video_encoder_send(void* encoder, const uint8_t* bytes, size_t length, int64_t time_us,
                                           char* error, size_t capacity)
{
    try {
        static_cast<EncoderSelection*>(encoder)->active().send(bytes, length, time_us);
        return 0;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" int g7link_video_encoder_receive(void* pointer, const uint8_t** bytes, size_t* length, bool* keyframe,
                                              char* error, size_t capacity)
{
    try {
        auto& encoder = static_cast<EncoderSelection*>(pointer)->active();
        encoder.functions.packet_unref(encoder.packet);
        const int result = encoder.functions.receive(encoder.context, encoder.packet);
        if (result == AVERROR(EAGAIN) || result == AVERROR_EOF) return 0;
        encoder.functions.check(result, "Receive video packet");
        *bytes = encoder.packet->data;
        *length = encoder.packet->size;
        *keyframe = (encoder.packet->flags & AV_PKT_FLAG_KEY) != 0;
        return 1;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" void g7link_video_encoder_request_keyframe(void* pointer)
{
    auto& selected = *static_cast<EncoderSelection*>(pointer);
    if (selected.current) selected.current->keyframe_requested = true;
}

extern "C" bool g7link_video_encoder_set_bitrate(void* pointer, int bitrate)
{
    auto& selected = *static_cast<EncoderSelection*>(pointer);
    if (!selected.current) return false;
    auto& encoder = *selected.current;
    if (bitrate <= 0) return false;
    // NVENC and QSV reconfigure these fields on the next submitted frame.
    if (encoder.device_type == AV_HWDEVICE_TYPE_CUDA || encoder.device_type == AV_HWDEVICE_TYPE_QSV) {
        encoder.set_rate(bitrate, RateMode::Driver);
        selected.bitrate = bitrate;
        return true;
    }
    const auto* option = encoder.functions.find_option(encoder.context, "b", nullptr, 0, 0);
    if (option && (option->flags & AV_OPT_FLAG_RUNTIME_PARAM)
        && encoder.functions.integer_option(encoder.context, "b", bitrate, 0) >= 0) {
        selected.bitrate = bitrate;
        return true;
    }
    // VAAPI: a new encoder at the new rate, if it's time for one. The old one stays on failure.
    try {
        return selected.rebuild(bitrate);
    } catch (const std::exception&) {
        return false;
    }
}

extern "C" void* g7link_video_decoder_create(bool hevc, char* error, size_t capacity)
{
    try {
        return new DecoderSelection(hevc);
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return nullptr;
    }
}

extern "C" void g7link_video_decoder_destroy(void* decoder) { delete static_cast<DecoderSelection*>(decoder); }

extern "C" bool g7link_video_decoder_next_device(void* pointer, char* error, size_t capacity)
{
    try {
        static_cast<DecoderSelection*>(pointer)->select_next(true);
        return true;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return false;
    }
}

extern "C" const char* g7link_video_decoder_backend(const void* pointer)
{
    const auto& selected = *static_cast<const DecoderSelection*>(pointer);
    if (!selected.current) return "unavailable";
    const auto& decoder = *selected.current;
    if (!decoder.device) return "software";
    const auto* device = reinterpret_cast<const AVHWDeviceContext*>(decoder.device->data);
    const char* name = decoder.functions.device_name(device->type);
    return name ? name : "unknown";
}

extern "C" int g7link_video_decoder_send(void* pointer, const uint8_t* bytes, size_t length,
                                           char* error, size_t capacity)
{
    try {
        auto& decoder = static_cast<DecoderSelection*>(pointer)->active();
        if (length > std::numeric_limits<int>::max()) throw std::runtime_error("Video packet is too large");
        decoder.functions.packet_unref(decoder.packet);
        decoder.functions.check(decoder.functions.new_packet(decoder.packet, static_cast<int>(length)),
                                "Allocate compressed packet");
        std::memcpy(decoder.packet->data, bytes, length);
        decoder.functions.check(decoder.functions.send_packet(decoder.context, decoder.packet),
                                "Submit compressed packet");
        return 0;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" int g7link_video_decoder_receive(void* pointer, G7LinkDecodedNv12* frame,
                                              char* error, size_t capacity)
{
    try {
        auto& decoder = static_cast<DecoderSelection*>(pointer)->active();
        decoder.functions.frame_unref(decoder.hardware);
        const int result = decoder.functions.receive_frame(decoder.context, decoder.hardware);
        if (result == AVERROR(EAGAIN) || result == AVERROR_EOF) return 0;
        decoder.functions.check(result, "Receive decoded picture");
        AVFrame* picture = decoder.hardware;
        if (decoder.device) {
            decoder.functions.frame_unref(decoder.software);
            decoder.software->format = AV_PIX_FMT_NV12;
            decoder.functions.check(decoder.functions.transfer(decoder.software, decoder.hardware, 0),
                                    "Download decoded picture");
            decoder.functions.check(decoder.functions.copy_properties(decoder.software, decoder.hardware),
                                    "Copy picture metadata");
            picture = decoder.software;
        }
        *frame = decoded_picture(decoder, picture);
        return 1;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" void g7link_video_decoder_flush(void* pointer)
{
    auto& selected = *static_cast<DecoderSelection*>(pointer);
    if (!selected.current) return;
    auto& decoder = *selected.current;
    decoder.functions.flush(decoder.context);
    decoder.functions.frame_unref(decoder.hardware);
    decoder.functions.frame_unref(decoder.software);
    decoder.functions.packet_unref(decoder.packet);
}

extern "C" void* g7link_video_aac_encoder_create(int sample_rate, int channels, int bitrate,
                                                 char* error, size_t capacity)
{
    try {
        return new AacEncoder(sample_rate, channels, bitrate);
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return nullptr;
    }
}

extern "C" void g7link_video_aac_encoder_destroy(void* encoder)
{
    delete static_cast<AacEncoder*>(encoder);
}

extern "C" int g7link_video_aac_encoder_send(void* encoder, const int16_t* pcm, size_t frames,
                                                 char* error, size_t capacity)
{
    try {
        static_cast<AacEncoder*>(encoder)->send(pcm, frames);
        return 0;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" int g7link_video_aac_encoder_receive(void* encoder, const uint8_t** bytes, size_t* length,
                                                    char* error, size_t capacity)
{
    try {
        return static_cast<AacEncoder*>(encoder)->receive(bytes, length);
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" void* g7link_video_aac_decoder_create(char* error, size_t capacity)
{
    try {
        return new AacDecoder();
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return nullptr;
    }
}

extern "C" void g7link_video_aac_decoder_destroy(void* decoder)
{
    delete static_cast<AacDecoder*>(decoder);
}

extern "C" int g7link_video_aac_decoder_send(void* decoder, const uint8_t* bytes, size_t length,
                                                 char* error, size_t capacity)
{
    try {
        static_cast<AacDecoder*>(decoder)->send(bytes, length);
        return 0;
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}

extern "C" int g7link_video_aac_decoder_receive(void* decoder, const int16_t** pcm, size_t* frames,
                                                    int* sample_rate, int* channels, char* error, size_t capacity)
{
    try {
        return static_cast<AacDecoder*>(decoder)->receive(pcm, frames, sample_rate, channels);
    } catch (const std::exception& failure) {
        report(error, capacity, failure);
        return -1;
    }
}
