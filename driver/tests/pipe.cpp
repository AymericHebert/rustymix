#include "../Source/Main/MicPipe.h"
#include <algorithm>
#include <array>
#include <cassert>
#include <deque>
#include <random>

int main() {
    MicPipe pipe{};
    static_assert(MicPipe::Capacity == 7680, "40 ms PCM");
    std::mt19937 rng(42);
    std::deque<unsigned char> expected;
    std::array<unsigned char, 12288> block{};
    bool render = false, capture = false, blocked = false;
    for (unsigned i=0; i<10000; ++i) {
        const unsigned n = (rng() % (block.size()/4)) * 4;
        switch (rng() % 20) {
        case 0:
            render = !render;
            pipe.Running(false, render);
            expected.clear();
            break;
        case 1:
            capture = !capture;
            pipe.Running(true, capture);
            expected.clear();
            break;
        case 2:
            blocked = !blocked;
            pipe.Block(blocked);
            expected.clear();
            break;
        default:
            if (rng() & 1) {
                std::generate_n(block.begin(), n, [&] {return static_cast<unsigned char>(rng());});
                pipe.Push(block.data(), n);
                if (render && capture && !blocked) {
                    expected.insert(expected.end(), block.begin(), block.begin()+n);
                    while (expected.size()>MicPipe::Capacity) expected.pop_front();
                }
            } else {
                block.fill(0x7f);
                pipe.Pull(block.data(), n);
                for (unsigned j=0; j<n; ++j) {
                    assert(block[j] == (expected.empty() ? 0 : expected.front()));
                    if (!expected.empty()) expected.pop_front();
                }
                assert(block[n]==0x7f);
            }
        }
        assert(pipe.used == expected.size());
        assert(pipe.head < MicPipe::Capacity);
    }
    pipe.Running(true,false);
    pipe.Running(false,false);
    pipe.Block(false);
    pipe.Running(true,true);
    pipe.Running(false,true);
    block.fill(42);
    pipe.Push(block.data(),1920);
    pipe.Running(true,false);
    pipe.Running(true,true);
    pipe.Pull(block.data(),1920);
    assert(std::all_of(block.begin(),block.begin()+1920,[](unsigned char b){return !b;}));
}
