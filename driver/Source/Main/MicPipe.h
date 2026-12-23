// RustyMix microphone transport. All callers serialize access using one spin lock.
// No locks, dynamic allocation or Windows dependencies within the queue itself.
#pragma once
#include <string.h>

struct MicPipe {
    // Stereo PCM16 at 48 kHz. Never build up more than 40 ms of audio.
    enum : unsigned { Frame = 4, Capacity = 48 * Frame * 40 };
    unsigned char samples[Capacity];
    unsigned head, used;
    bool rendering, capturing, blocked;

    void Clear() {
        head = used = 0;
        memset(samples, 0, Capacity);
    }

    void Running(bool input, bool active) {
        bool& state = input ? capturing : rendering;
        if (state != active) {
            state = active;
            Clear();
        }
    }

    void Block(bool value) {
        blocked = value;
        Clear();
    }

    void Push(const unsigned char* src, unsigned bytes) {
        if (blocked || !rendering || !capturing || bytes % Frame) return;
        if (bytes > Capacity) {
            src += bytes - Capacity;
            bytes = Capacity;
        }
        if (used > Capacity - bytes) {
            head = (head + used - (Capacity - bytes)) % Capacity;
            used = Capacity - bytes;
        }
        const unsigned tail = (head + used) % Capacity;
        const unsigned first = bytes < Capacity - tail ? bytes : Capacity - tail;
        memcpy(samples + tail, src, first);
        memcpy(samples, src + first, bytes - first);
        used += bytes;
    }

    void Pull(unsigned char* dst, unsigned bytes) {
        if (bytes % Frame) {
            memset(dst, 0, bytes);
            return;
        }
        const unsigned count = bytes < used ? bytes : used;
        const unsigned first = count < Capacity - head ? count : Capacity - head;
        memcpy(dst, samples + head, first);
        memcpy(dst + first, samples, count - first);
        memset(dst + count, 0, bytes - count);
        head = (head + count) % Capacity;
        used -= count;
    }
};
