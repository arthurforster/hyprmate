#pragma once

#include <coroutine>
#include <exception>
#include <utility>

namespace Hyprmate {
    // Minimal lazy coroutine. Destroying a Task destroys everything it is waiting for, so
    // cancelling a running command is just dropping its root Task.
    class Task {
      public:
        struct promise_type {
            std::coroutine_handle<> continuation;
            std::exception_ptr      error;

            Task                    get_return_object() {
                return Task{std::coroutine_handle<promise_type>::from_promise(*this)};
            }
            std::suspend_always initial_suspend() noexcept {
                return {};
            }
            struct SFinal {
                bool await_ready() noexcept {
                    return false;
                }
                std::coroutine_handle<> await_suspend(std::coroutine_handle<promise_type> h) noexcept {
                    return h.promise().continuation ? h.promise().continuation : std::noop_coroutine();
                }
                void await_resume() noexcept {}
            };
            SFinal final_suspend() noexcept {
                return {};
            }
            void return_void() {}
            void unhandled_exception() {
                error = std::current_exception();
            }
        };

        Task() = default;
        explicit Task(std::coroutine_handle<promise_type> h) : m_handle(h) {}
        Task(const Task&)            = delete;
        Task& operator=(const Task&) = delete;
        Task(Task&& o) noexcept : m_handle(std::exchange(o.m_handle, {})) {}
        Task& operator=(Task&& o) noexcept {
            if (this != &o) {
                reset();
                m_handle = std::exchange(o.m_handle, {});
            }
            return *this;
        }
        ~Task() {
            reset();
        }

        void reset() {
            if (m_handle)
                std::exchange(m_handle, {}).destroy();
        }
        bool done() const {
            return !m_handle || m_handle.done();
        }
        void start() {
            m_handle.resume();
        }
        void rethrow() const {
            if (m_handle && m_handle.promise().error)
                std::rethrow_exception(m_handle.promise().error);
        }
        explicit operator bool() const {
            return !!m_handle;
        }

        // awaiting a child task
        bool await_ready() const noexcept {
            return false;
        }
        std::coroutine_handle<> await_suspend(std::coroutine_handle<> parent) noexcept {
            m_handle.promise().continuation = parent;
            return m_handle;
        }
        void await_resume() const {
            rethrow();
        }

      private:
        std::coroutine_handle<promise_type> m_handle;
    };
}
