# Output only the metrics used by Nullwave; the CLI payload may also contain account details.
require 'json'
require 'base64'

begin
  input = STDIN.read(131_073)
  exit if input.bytesize > 131_072
  data = JSON.parse(input)
  exit unless data['product'] == 'antigravity' && File.realpath(data.fetch('cwd')) == File.realpath(ENV.fetch('NULLWAVE_AGY_PROJECT'))
  id = data['conversation_id'].to_s
  metrics = { id: id, state: data['agent_state'], waiting: data['tool_confirmation_pending'] == true }
  unless id.empty?
    metrics[:model] = (data['model'] || {}).slice('id', 'display_name', 'effort')
    window = data['context_window'] || {}
    metrics[:window] = window.slice('total_input_tokens', 'total_output_tokens', 'context_window_size', 'used_percentage')
    metrics[:last] = window['current_usage']&.slice('input_tokens', 'output_tokens', 'cache_read_input_tokens', 'cache_creation_input_tokens')
    metrics[:usd] = (data['cost'] || {})['total_usd']
  end
  puts "NW-AGY:#{ENV.fetch('NULLWAVE_AGY_TOKEN')}:#{Base64.strict_encode64(JSON.generate(metrics))}"
rescue JSON::ParserError, KeyError, SystemCallError, TypeError, NoMethodError
  exit
end
